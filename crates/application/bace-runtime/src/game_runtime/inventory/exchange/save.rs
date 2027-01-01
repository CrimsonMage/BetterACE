//! The operation includes both leases, all affected placements and the
//! expected versions of the whole change set. Replay only that frozen payload.
use super::*;
use crate::{
    game_inventory::{InventoryFreezeInput, freeze_inventory},
    placement_saves::{PlacementResolution, WRITER_RETRY_DELAY},
    saves::{SaveFailure, SaveSubmitError},
};

impl GameRuntime {
    pub(super) fn freeze_exchange(
        &self,
        w: &Work,
        ticket: InventoryTicket,
        transfers: Vec<(EntityId, EntityId)>,
        burden: [u64; 2],
    ) -> Result<Settlement, String> {
        let ids = w.pair.ids();
        let mut items = Vec::new();
        let mut leases = Vec::new();
        let mut extra = Vec::new();
        let wearers = w.gear.as_ref().map_or(&[][..], |g| g.wearers.as_slice());
        for id in ids {
            if let Some(wearer) = wearers.iter().find(|p| p.snapshot.binding().actor.0 == id) {
                let (sources, rows) = crate::inventory_service::freeze_participant(
                    wearer.work.as_ref().ok_or("missing prepared wearer")?,
                    &wearer.snapshot,
                    wearer.unix,
                    &self.online_saves,
                    &BTreeMap::new(),
                )?;
                items.extend(sources);
                extra.extend(rows.into_iter().filter(|r| {
                    !ticket
                        .proposal
                        .changes
                        .iter()
                        .any(|c| c.after.id.0 == r.object_id)
                }));
            } else {
                items.extend(self.online_saves.inventory_baselines(id));
            }
            leases.push(
                self.online_saves
                    .baseline(id)
                    .ok_or("exchange participant lease missing")?
                    .2,
            );
        }
        if let Some(fresh) = w.prepared.as_ref().and_then(|p| p.fresh.as_ref()) {
            let A::Give { item, .. } = w.action else {
                return Err("unexpected fresh trade item".into());
            };
            if wearers.is_empty() {
                items.push(fresh.frozen.clone());
            }
            crate::stack_factory::check_stack_bindings(&items, item, fresh.item.id)?;
        }
        let operation_id = format!(
            "exchange:{}:{}:{}",
            self.bootstrap.world_owner.epoch(),
            ids[0],
            ticket.operation
        );
        let positions = BTreeMap::new();
        let input = InventoryFreezeInput {
            operation_id: &operation_id,
            proposal: &ticket.proposal,
            items: &[],
            other_snapshots: &extra,
            leases: &leases,
            storage_views: &[],
            admitted_positions: &positions,
        };
        for wearer in wearers {
            let patch = wearer
                .work
                .as_ref()
                .and_then(|w| w.operation.equipment.as_ref())
                .ok_or("missing exchange equipment patch")?;
            items = crate::equipment_effects::equipment_freeze_items(
                &InventoryFreezeInput {
                    items: &items,
                    ..input
                },
                patch,
            )
            .map_err(|e| e.to_string())?;
        }
        let op = freeze_inventory(InventoryFreezeInput {
            items: &items,
            ..input
        })
        .map_err(|e| format!("exchange freeze: {e:?}"))?;
        let save = PendingPlacementSave::new(op)
            .map_err(|e| format!("exchange operation bounds: {e:?}"))?;
        let preparing = contents::Contents::prepare(self, &ticket, &transfers, &save, ids)?;
        let coins = self.exchange_coins(&items, &ticket, &transfers, ids)?;
        Ok(Settlement {
            coins,
            preparing,
            contents: None,
            ticket,
            transfers,
            burden,
            save,
            submitted: false,
            retry: None,
        })
    }
    pub(super) fn poll_exchange_save(&mut self, w: &mut Work) -> Result<Option<A>, String> {
        let s = w.settlement.as_mut().ok_or("missing exchange settlement")?;
        if s.preparing.is_some() {
            // No write has been attempted yet. A disconnect during DAT
            // preparation can still safely unwind both reservations.
            if (0..2).any(|i| !self.endpoint_online(w.pair, i)) {
                return Ok(Some(A::Reject(s.ticket.operation)));
            }
            let Some(prepared) = ready(&mut s.preparing) else {
                return Ok(None);
            };
            match prepared {
                Ok(contents) => s.contents = Some(contents),
                Err(reason) => {
                    self.diagnostic("warn", "game.exchange_appearance", &reason);
                    return Ok(Some(A::Reject(s.ticket.operation)));
                }
            }
        }
        if s.retry.is_some_and(|t| Instant::now() < t) {
            return Ok(None);
        }
        if !s.submitted {
            match s.save.submit(&self.saves.handle) {
                Ok(()) => s.submitted = true,
                Err(SaveSubmitError::Full) => return Ok(None),
                Err(e) => return Err(format!("exchange writer: {e:?}")),
            }
        }
        let Some(result) = s.save.poll() else {
            return Ok(None);
        };
        s.submitted = false;
        match result {
            PlacementResolution::Committed(_) => {
                Ok(Some(A::Commit(bace_simulation::InventoryReceipt {
                    operation: s.ticket.operation,
                    revisions: s
                        .ticket
                        .proposal
                        .changes
                        .iter()
                        .map(|c| (c.after.id, c.after.revision))
                        .collect(),
                })))
            }
            PlacementResolution::Rejected(SaveFailure::WriterContended) => {
                s.retry = Some(Instant::now() + WRITER_RETRY_DELAY);
                Ok(None)
            }
            PlacementResolution::Rejected(e) => {
                self.diagnostic("warn", "game.exchange_rollback", &e.to_string());
                Ok(Some(A::Reject(s.ticket.operation)))
            }
            PlacementResolution::Uncertain(e) => {
                self.diagnostic("error", "game.exchange_uncertain", &e);
                s.retry = Some(Instant::now() + WRITER_RETRY_DELAY);
                Ok(None)
            }
        }
    }
}

// Player_Commerce.UpdateCoinValue sums Value across all carried coin stacks.
// Derive the net change from the frozen transfers, including coins in bags.
impl GameRuntime {
    fn exchange_coins(
        &self,
        items: &[crate::game_inventory::FrozenInventoryItem],
        ticket: &InventoryTicket,
        transfers: &[(EntityId, EntityId)],
        actors: [u32; 2],
    ) -> Result<[Option<i32>; 2], String> {
        let mut before = [0i64; 2];
        let mut coins = std::collections::BTreeSet::new();
        for row in items.iter().filter(|r| r.entity.state.weenie_type == 9) {
            let id = row.entity.object_id;
            coins.insert(id);
            if row.placement.is_none() {
                continue;
            }
            let owner = self
                .online_saves
                .item_baseline(id)
                .ok_or("missing coin owner")?
                .0;
            let value = row
                .entity
                .state
                .properties
                .ints
                .iter()
                .find(|p| p.id == 19)
                .map_or(0, |p| p.value);
            before[usize::from(owner == actors[1])] += i64::from(value);
        }
        let mut after = before;
        for &(id, from) in transfers {
            if !coins.contains(&id.0) {
                continue;
            }
            let item = &ticket
                .proposal
                .changes
                .iter()
                .find(|c| c.after.id == id)
                .ok_or("missing coin transfer")?
                .after;
            let amount = i64::from(
                item.unit_value
                    .checked_mul(item.stack)
                    .ok_or("invalid coin amount")?,
            );
            let giver = usize::from(from.0 == actors[1]);
            after[giver] -= amount;
            after[1 - giver] += amount;
        }
        let mut result = [None; 2];
        for i in 0..2 {
            if before[i] != after[i] {
                if after[i] < 0 {
                    return Err("negative coin balance".into());
                }
                result[i] = Some(i32::try_from(after[i]).map_err(|_| "coin balance overflow")?);
            }
        }
        Ok(result)
    }
}

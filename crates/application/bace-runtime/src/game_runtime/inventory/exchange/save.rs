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
        for id in ids {
            items.extend(self.online_saves.inventory_baselines(id));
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
            items.push(fresh.frozen.clone());
            crate::stack_factory::check_stack_bindings(&items, item, fresh.item.id)?;
        }
        let operation_id = format!(
            "exchange:{}:{}:{}",
            self.bootstrap.world_owner.epoch(),
            ids[0],
            ticket.operation
        );
        let op = freeze_inventory(InventoryFreezeInput {
            operation_id: &operation_id,
            proposal: &ticket.proposal,
            items: &items,
            other_snapshots: &[],
            leases: &leases,
            storage_views: &[],
            admitted_positions: &BTreeMap::new(),
        })
        .map_err(|e| format!("exchange freeze: {e:?}"))?;
        let save = PendingPlacementSave::new(op)
            .map_err(|e| format!("exchange operation bounds: {e:?}"))?;
        Ok(Settlement {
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

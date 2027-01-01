//! ACE Player_Inventory.RemoveItemForGive, 3555–3606. Keep the original
//! NPC operation and checkpoint through both equipment preparation steps.
use super::*;
use crate::game_runtime::inventory::{TransferSources, project_force_motion, unwield};
use crate::inventory_service::InventoryWork;
use bace_inventory::ItemPlace;
use bace_replication::InventoryProjection as P;
use bace_simulation::{InventoryMotion, InventoryOperation, PreparedEquipmentPhysical};

#[derive(Default)]
pub(super) struct Gear {
    cold: Option<Job<Result<TransferSources, String>>>,
    sources: Option<TransferSources>,
    physical: Option<Job<Result<PreparedEquipmentPhysical, String>>>,
    pub operation: Option<Box<InventoryOperation>>,
    pub prepared: bool,
    pub rejection: Option<String>,
    pub motion: Option<InventoryMotion>,
    published: bool,
}

impl HandIn {
    fn gear_work(&self, epoch: u64) -> Result<InventoryWork, String> {
        let operation = self
            .gear
            .as_ref()
            .and_then(|g| g.operation.as_deref())
            .ok_or("missing hand-in equipment")?;
        let ticket = self.ticket.as_ref().ok_or("missing hand-in ticket")?;
        if operation.binding != self.binding
            || operation.actor_revision != ticket.character_revision
            || operation.ticket.operation != ticket.inventory.operation
            || operation.equipment.is_none()
        {
            return Err("hand-in equipment identity mismatch".into());
        }
        Ok(InventoryWork {
            binding: self.binding,
            operation: operation.clone(),
            external: vec![],
            fresh: None,
            storage_views: vec![],
            world_epoch: epoch,
        })
    }

    pub(super) fn freeze_wearer(
        &self,
        epoch: u64,
        online: &crate::online_player_saves::OnlinePlayerSaveService,
        lease: bace_persistence::CharacterLease,
    ) -> Result<
        (
            Vec<crate::game_inventory::FrozenInventoryItem>,
            Vec<bace_persistence::SaveSnapshot>,
        ),
        String,
    > {
        let work = self.gear_work(epoch)?;
        let ticket = self.ticket.as_ref().ok_or("missing hand-in ticket")?;
        let (snapshot, unix) = self.snapshot.as_ref().ok_or("hand-in capture missing")?;
        let positions = BTreeMap::new();
        let (items, mut rows) = crate::inventory_service::freeze_participant(
            &work, snapshot, *unix, online, &positions,
        )?;
        rows.retain(|s| {
            !ticket
                .inventory
                .proposal
                .changes
                .iter()
                .any(|c| c.after.id.0 == s.object_id)
        });
        let items = crate::equipment_effects::equipment_freeze_items(
            &crate::game_inventory::InventoryFreezeInput {
                operation_id: "npc-hand-in-replaced",
                proposal: &ticket.inventory.proposal,
                items: &items,
                other_snapshots: &rows,
                leases: &[lease],
                storage_views: &[],
                admitted_positions: &positions,
            },
            work.operation
                .equipment
                .as_ref()
                .ok_or("missing hand-in patch")?,
        )
        .map_err(|e| e.to_string())?;
        Ok((items, rows))
    }
}

impl GameRuntime {
    pub(super) fn poll_handin_wearer(&mut self, source: EntityId) -> Result<(), String> {
        let h = self.npc.handins.get(&source).ok_or("missing NPC hand-in")?;
        let ticket = h.ticket.as_ref().ok_or("missing NPC ticket")?;
        let Some(change) = ticket.inventory.proposal.changes.iter().find(|c| {
            c.after.id == h.request.item
                && c.before.as_ref().is_some_and(
                    |b| matches!(b.place,ItemPlace::Contained{equipped,..} if equipped!=0),
                )
        }) else {
            return self.prepare_handin_write(source);
        };
        if h.gear.as_ref().is_some_and(|g| g.prepared) {
            return self.prepare_handin_write(source);
        }
        let (snapshot, unix) = h.snapshot.as_ref().ok_or("missing hand-in snapshot")?;
        if h.gear.is_none() {
            let root = (h.request.item, h.binding.actor);
            let transfers = if change.after.place == ItemPlace::Removed {
                std::slice::from_ref(&root)
            } else {
                &[]
            };
            let cold = self.transfer_gear_sources(
                PlayerSnapshotOperation::NpcHandIn {
                    operation: ticket.inventory.operation,
                },
                transfers,
                ticket.character_revision,
                snapshot,
                *unix,
            )?;
            self.npc
                .handins
                .get_mut(&source)
                .expect("retained hand-in")
                .gear = Some(Box::new(Gear {
                cold: Some(cold),
                ..Default::default()
            }));
            return Ok(());
        }
        let gear = h.gear.as_ref().expect("gear");
        if let Some(reason) = &gear.rejection {
            return Err(reason.clone());
        }
        if gear.operation.is_some() && gear.physical.is_none() {
            let job = self.equipment_physical_job(
                &h.gear_work(self.bootstrap.world_owner.epoch())?,
                snapshot,
                *unix,
                gear.sources
                    .as_ref()
                    .ok_or("missing wearer sources")?
                    .dat
                    .clone(),
            )?;
            self.npc
                .handins
                .get_mut(&source)
                .expect("retained hand-in")
                .gear
                .as_mut()
                .expect("gear")
                .physical = Some(job);
            return Ok(());
        }
        let h = self.npc.handins.get_mut(&source).expect("retained hand-in");
        let gear = h.gear.as_mut().expect("gear");
        let ticket = h.ticket.as_ref().expect("retained ticket");
        if let Some(sources) = ready(&mut gear.cold) {
            let sources = sources?;
            self.npc
                .coordinator
                .enqueue_handin_effects(ticket, Box::new(sources.effects.clone()))?;
            gear.sources = Some(sources);
            h.phase = Phase::Effects;
        } else if let Some(physical) = ready(&mut gear.physical) {
            self.npc
                .coordinator
                .enqueue_handin_physical(ticket, Box::new(physical?))?;
            h.phase = Phase::Physical;
        }
        Ok(())
    }

    pub(super) fn publish_handin_wearer(&mut self, source: EntityId) -> Result<bool, String> {
        let h = &self.npc.handins[&source];
        if !h.committed || h.gear.as_ref().is_none_or(|g| g.published) {
            return Ok(true);
        }
        if !self.observer_room(1, 1024 * 1024) {
            return Ok(false);
        }
        let gear = h.gear.as_ref().expect("committed hand-in equipment");
        let op = gear
            .operation
            .as_deref()
            .ok_or("missing committed hand-in effects")?;
        let sources = gear.sources.as_ref().ok_or("missing hand-in appearance")?;
        let key = h.key;
        let actor = h.binding.actor;
        let item = h.request.item;
        let motion = gear.motion;
        let appearance = sources.appearance.clone();
        let dat = sources.dat.clone();
        let op = op.clone();
        let mode = h
            .snapshot
            .as_ref()
            .and_then(|(snapshot, _)| snapshot.combat_mode());
        let visibility = self.equipment_visibility_for(&op, key, None, &appearance, mode)?;
        match self
            .visibility
            .service
            .replace_equipment_blueprint(&visibility)
        {
            Ok(()) => {}
            Err(crate::visibility_service::VisibilityServiceError::Capacity) => return Ok(false),
            Err(e) => return Err(format!("NPC dequip visibility: {e:?}")),
        }
        let mut steps: Vec<P<'_>> = vec![];
        let mut public = vec![];
        let mut limits =
            crate::game_runtime::inventory::output::batch_limits(self.limits.message_bytes);
        limits.max_bytes = 1024 * 1024;
        let mut broadcasts = vec![];
        if let Some(change) = op
            .ticket
            .proposal
            .changes
            .iter()
            .find(|c| c.after.id == item && c.after.place == ItemPlace::Removed)
        {
            let Some(ItemPlace::Contained { equipped, .. }) =
                change.before.as_ref().map(|b| b.place)
            else {
                return Err("missing NPC worn placement".into());
            };
            unwield(
                &mut steps,
                &mut public,
                actor,
                item,
                equipped,
                &visibility.model,
            );
            let source_item = &self.npc.handins[&source]
                .gear
                .as_ref()
                .expect("committed gear")
                .sources
                .as_ref()
                .expect("gear sources")
                .unwield_source;
            if let Some(source_item) = source_item {
                broadcasts = self.item_broadcasts(
                    &op,
                    item,
                    source_item,
                    bace_emotes::ItemTrigger::Unwield as u32,
                    &mut limits,
                )?;
            }
        }
        let effects = self.equipment_messages(&op, &dat)?;
        effects.append(&op, 0, &mut steps)?;
        if !steps.is_empty() || motion.is_some() {
            let replica = self
                .players
                .replication(actor)
                .ok_or("missing NPC wearer")?;
            if replica.binding != op.binding || replica.key != key {
                return Err("NPC wearer session mismatch".into());
            }
            let mut candidate = replica.properties.proposal_copy();
            let motion = motion
                .map(|m| project_force_motion(m, &mut candidate, &mut limits))
                .transpose()?;
            let batch = replica
                .events
                .project_inventory_with_actor(
                    op.binding,
                    &steps,
                    &mut replica.item_properties,
                    Some(&mut candidate),
                    crate::game_runtime::inventory::output::object_limits(
                        self.limits.message_bytes,
                    ),
                    limits,
                )
                .map_err(|e| format!("NPC gear projection: {e:?}"))?;
            replica.properties = candidate;
            let observers = public
                .into_iter()
                .map(|idx| batch.messages[idx].clone())
                .chain(motion.iter().cloned())
                .collect::<Vec<_>>();
            if !observers.is_empty() {
                self.retain_observer_messages(vec![(actor, observers)])?
            }
            self.network_output
                .push_back(NetworkCommand::SendOrderedBatch {
                    key,
                    messages: batch
                        .messages
                        .into_iter()
                        .chain(motion)
                        .chain(broadcasts)
                        .map(|m| (m.queue, m.bytes))
                        .collect(),
                });
        }
        self.npc
            .handins
            .get_mut(&source)
            .expect("held")
            .gear
            .as_mut()
            .expect("gear")
            .published = true;
        Ok(true)
    }
}

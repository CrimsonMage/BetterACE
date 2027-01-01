//! Delayed PickUp PopUp actions are private to the acquiring session. Arm
//! only after the placement and its inventory output are both accepted.
use super::*;
use bace_inventory::ItemPlace;
use bace_replication::NpcPrivateEvent;

pub(super) struct Popup {
    key: SessionKey,
    binding: CharacterBinding,
    message: String,
}

pub(super) type PendingPopup = ((Duration, u64), Popup);

impl GameRuntime {
    pub(super) fn prepare_pickup_popup(
        &self,
        completion: &InventoryCompletion,
        key: SessionKey,
    ) -> Option<PendingPopup> {
        let op = &completion.work.operation;
        let (InventoryRequest::Move { item, .. } | InventoryRequest::Equip { item, .. }) =
            op.request
        else {
            return None;
        };
        let change = op
            .ticket
            .proposal
            .changes
            .iter()
            .find(|change| change.after.id == item)?;
        if !completion.committed
            || !matches!(change.after.place, ItemPlace::Contained { .. })
            || matches!(op.request, InventoryRequest::Equip { .. })
                && !change
                    .before
                    .as_ref()
                    .is_some_and(|c| c.place == ItemPlace::World)
            || !completion
                .work
                .external
                .iter()
                .any(|row| row.entity.object_id == item.0)
        {
            return None;
        }
        let saved = self
            .online_saves
            .inventory_baseline(op.binding.actor.0, item.0)?;
        if saved.entity.mutation_revision != change.after.revision
            || saved.entity.state.weenie_id != change.after.template
        {
            return None;
        }
        let (delay, message) = bace_emotes::NativeProgram::pickup_popup(&saved.entity.state)?;
        Some((
            (self.last_elapsed.saturating_add(delay), op.ticket.operation),
            Popup {
                key,
                binding: op.binding,
                message: message.into(),
            },
        ))
    }

    pub(super) fn poll_pickup_popups(&mut self) -> Result<(), String> {
        for _ in 0..16 {
            let Some((&id, popup)) = self.inventory.popups.first_key_value() else {
                break;
            };
            if id.0 > self.last_elapsed {
                break;
            }
            if self
                .sessions
                .get(&popup.key)
                .is_some_and(|s| !s.disconnected && !s.terminated)
                && let Some(replica) = self.players.replication(popup.binding.actor)
                && replica.key == popup.key
                && replica.binding == popup.binding
            {
                if self.network_output.len() >= self.limits.messages {
                    break;
                }
                let message = replica
                    .events
                    .project_npc_event(
                        popup.binding,
                        NpcPrivateEvent::Popup(&popup.message),
                        output::batch_limits(self.limits.message_bytes),
                    )
                    .map_err(|e| format!("inventory popup projection {e:?}"))?;
                self.network_output
                    .push_back(NetworkCommand::SendOrderedBatch {
                        key: popup.key,
                        messages: vec![(message.queue, message.bytes)],
                    });
            }
            self.inventory.popups.remove(&id);
        }
        Ok(())
    }
}

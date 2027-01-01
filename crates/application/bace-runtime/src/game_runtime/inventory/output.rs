//! The committed row supplies gameplay qualities and placement. Verified DATs
//! supply the model; canonical replication supplies all sequences.
mod emotes;
use super::*;
use crate::{
    inventory_service::project_with_effects,
    player_entry::{EntryObjectState, prepare_entry_object, prepare_item_model},
};
use bace_inventory::ItemPlace;
use bace_replication::{BatchLimits, ReplicationMessage, Sequences};
use bace_storage_codec::ItemSaveV4;
use bace_wire::{ObjectCodecLimits, PhysicsMovement};
impl GameRuntime {
    pub(super) fn project_inventory_rejection(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        item: EntityId,
        error: u32,
        rejection: &str,
    ) -> Result<(), String> {
        self.diagnostic(
            "warn",
            "game.inventory_rejected",
            &format!(
                "session {} generation {} item {:#010x}: {rejection}",
                key.id, key.generation, item.0
            ),
        );
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("inventory rejection replication owner missing")?;
        if replica.key != key || replica.binding != binding {
            return Err("inventory rejection session mismatch".into());
        }
        let event = bace_wire::InventoryEvent::SaveFailed {
            item_id: item.0,
            error,
        };
        let batch = replica
            .events
            .project_inventory(
                binding,
                &[bace_replication::InventoryProjection::Event(event)],
                &mut replica.item_properties,
                object_limits(self.limits.message_bytes),
                batch_limits(self.limits.message_bytes),
            )
            .map_err(|e| format!("inventory rejection projection: {e:?}"))?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(())
    }
    pub(super) fn project_inventory(&mut self, lane: &mut InventoryLane) -> Result<(), String> {
        if self.network_output.len() >= self.limits.messages {
            return Ok(());
        }
        if let Some(pending) = lane.pending.as_mut()
            && let Some(motion) = pending.motions.front()
        {
            let replica = self
                .players
                .replication(pending.binding.actor)
                .ok_or("inventory motion replication owner missing")?;
            if replica.key != pending.key || motion.actor != pending.binding.actor {
                return Err("inventory motion binding mismatch".into());
            }
            let view = bace_wire::MovementDescription {
                autonomous: false,
                motion_flags: 0,
                current_style: motion.style as u16,
                body: bace_wire::MotionBody::State {
                    state: bace_wire::InterpretedMotion {
                        current_style: Some(motion.style as u16),
                        forward_command: Some(motion.command.unwrap_or(0x41000003) as u16),
                        ..Default::default()
                    },
                    sticky_object: None,
                },
            };
            let output = bace_replication::project_server_motion(
                motion.actor.0,
                &view,
                &mut replica.properties,
                batch_limits(self.limits.message_bytes),
            )
            .map_err(|e| format!("inventory motion projection: {e:?}"))?;
            self.network_output.push_back(NetworkCommand::Send {
                key: pending.key,
                queue: output.queue,
                bytes: output.bytes,
            });
            pending.motions.pop_front();
            return Ok(());
        }
        if lane
            .pending
            .as_ref()
            .and_then(|p| p.completion.as_ref())
            .is_some_and(|c| c.committed && c.work.operation.equipment.is_some())
        {
            return self.project_inventory_equipment(lane);
        }
        let Some(pending) = lane.pending.as_ref() else {
            return Ok(());
        };
        if let Some(cause) = pending.rejection {
            let rejection = self
                .inventory
                .failures
                .get(&pending.key)
                .map(String::as_str)
                .unwrap_or("inventory request rejected without a retained cause");
            let rejection = rejection.to_owned();
            self.project_inventory_rejection(
                pending.key,
                pending.binding,
                item_id(pending.action),
                rejection_code(pending.action, cause),
                &rejection,
            )?;
            lane.pending = None;
            return Ok(());
        }
        let Some(completion) = &pending.completion else {
            return Ok(());
        };
        if !completion.committed {
            lane.pending.as_mut().expect("pending completion").rejection =
                Some(InventoryRejection::InvalidState);
            return Ok(());
        }
        let key = pending.key;
        let binding = pending.binding;
        let mut limits = batch_limits(self.limits.message_bytes);
        let popup = self.prepare_pickup_popup(completion, key);
        if popup.is_some() && self.inventory.popups.len() >= self.limits.messages {
            return Ok(());
        }
        let mut broadcasts =
            self.committed_item_broadcasts(completion, pending.item, &mut limits, false)?;
        let mut public = Vec::new();
        if let Some(sound) = placement_sound(completion, &mut limits)? {
            public.push(sound.clone());
            broadcasts.push(sound);
        }
        let mut spell = crate::game_runtime::healing_kits::food_magic::Output::default();
        let mut effects = Vec::new();
        if let Some(speech) = &completion.work.operation.speech {
            // WorldObject_Networking.EnqueueBroadcast requires a landblock
            // and physics. Only a committed ground root has both.
            if completion
                .work
                .operation
                .world_placement
                .is_some_and(|pose| pose.item == speech.item)
            {
                let bytes = bace_wire::ChatMessage::Speech {
                    text: &speech.program.say,
                    sender_name: &speech.program.speaker,
                    sender_id: speech.item.0,
                    chat_type: bace_wire::ChatMessageType::Emote as u32,
                }
                .encode()
                .map_err(|e| e.to_string())?;
                if bytes.len() > limits.max_message_bytes {
                    return Err("item speech length".into());
                }
                limits.max_messages = limits
                    .max_messages
                    .checked_sub(1)
                    .ok_or("item speech count")?;
                limits.max_bytes = limits
                    .max_bytes
                    .checked_sub(bytes.len())
                    .ok_or("item speech budget")?;
                let message = ReplicationMessage { queue: 9, bytes };
                public.push(message.clone());
                broadcasts.push(message);
            }
            if let Some((_, change)) = &speech.registry {
                spell.append_registry(binding.actor, change, &mut effects)?;
            } else if let Some(bace_emotes::ItemContinuation::Direct(text)) =
                &speech.program.continuation
            {
                effects.push(bace_replication::InventoryProjection::System {
                    text,
                    chat_type: bace_wire::ChatMessageType::Broadcast as u32,
                });
            }
        }
        if !public.is_empty() && !self.observer_room(1, public.iter().map(|m| m.bytes.len()).sum())
        {
            return Ok(());
        }
        self.sessions
            .get(&key)
            .and_then(|s| s.loading.as_ref())
            .ok_or("inventory output session metadata missing")?;
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("inventory canonical replication owner missing")?;
        if replica.key != key || replica.binding != binding {
            return Err("inventory output session binding mismatch".into());
        }
        let mut created = BTreeMap::new();
        let mut fresh_sequences = Vec::new();
        let mut removals = Vec::new();
        for change in &completion.work.operation.ticket.proposal.changes {
            if change.after.place == ItemPlace::Removed {
                removals.push(change.after.id);
            }
            if change.before.is_some() && replica.item_properties.contains_key(&change.after.id) {
                continue;
            }
            if change.after.place == ItemPlace::Removed {
                continue;
            }
            let id = change.after.id;
            if replica.item_properties.contains_key(&id) {
                return Err("fresh split sequence owner already exists".into());
            }
            let row = completion
                .snapshots
                .iter()
                .find(|row| row.object_id == id.0)
                .ok_or("fresh committed split row missing")?;
            let (saved, _) = crate::game_inventory::decode_inventory_item(&row.bytes, None)
                .map_err(|e| e.to_string())?;
            if !matches!(
                change.after.place,
                ItemPlace::Contained { equipped: 0, .. } | ItemPlace::World
            ) {
                return Err(
                    "fresh inventory description requires accepted world/wield attachment".into(),
                );
            }
            let appearance = pending
                .prepared
                .as_ref()
                .and_then(|p| p.appearance.as_ref())
                .ok_or("fresh split appearance closure missing")?;
            let character = self
                .character_assets
                .as_ref()
                .ok_or("entry chargen metadata missing")?;
            let sequences =
                Sequences::new(256).map_err(|e| format!("fresh sequence capacity: {e:?}"))?;
            let object = prepare_entry_object(
                id.0,
                &saved.entity.state,
                prepare_item_model(
                    &saved.entity.state,
                    &appearance.borrowed(character.char_gen()),
                )?,
                committed_state(&saved, &sequences)?,
            )?;
            created.insert(id, object);
            fresh_sequences.push((id, sequences));
        }
        if replica.item_properties.len() + fresh_sequences.len() > 1023
            || removals
                .iter()
                .any(|id| !replica.item_properties.contains_key(id))
        {
            return Err("inventory sequence identity/capacity".into());
        }
        let max = self.limits.message_bytes;
        let objects = object_limits(max);
        let fresh_ids: Vec<_> = fresh_sequences.iter().map(|(id, _)| *id).collect();
        for (id, sequences) in fresh_sequences {
            replica.item_properties.insert(id, sequences);
        }
        let projected = project_with_effects(
            completion,
            &mut replica.events,
            &mut replica.item_properties,
            &created,
            objects,
            limits,
            effects,
        );
        let batch = match projected {
            Ok(Some(batch)) => batch,
            other => {
                for id in fresh_ids {
                    replica.item_properties.remove(&id);
                }
                return Err(format!("inventory projection: {other:?}"));
            }
        };
        // Encoding validated the complete batch before advancing any counter.
        // Queue capacity was reserved above; no fallible work follows adoption.
        if let Some((id, popup)) = popup {
            self.inventory.popups.insert(id, popup);
        }
        for id in removals {
            replica.item_properties.remove(&id);
        }
        if let Some(placement) = completion.work.operation.world_placement {
            // The committed graph includes unchanged descendants of a dropped
            // pack and slot shifts of items still in the player's possession.
            for change in &completion.work.operation.ticket.proposal.changes {
                let id = change.after.id;
                if self
                    .online_saves
                    .inventory_baseline(binding.actor.0, id.0)
                    .is_none()
                    && let Some(counters) = replica.item_properties.remove(&id)
                    && id == placement.item
                {
                    self.visibility
                        .service
                        .retain_drop_counters(id, key, counters);
                }
            }
        }
        if !public.is_empty() {
            self.retain_observer_messages(vec![(binding.actor, public)])?;
        }
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .chain(broadcasts)
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        lane.pending = None;
        Ok(())
    }
}
pub(in crate::game_runtime) fn contained_state(
    source: &bace_content::WeenieV1,
    sequences: &Sequences,
) -> EntryObjectState {
    EntryObjectState {
        is_player: false,
        is_creature: false,
        physics_state: source
            .properties
            .ints
            .iter()
            .find(|p| p.id == 93)
            .map_or(0x00400c08, |p| p.value as u32),
        position: None,
        movement: Some(PhysicsMovement::AnimationFrame(101)),
        parent: None,
        children: vec![],
        velocity: [0.; 3],
        acceleration: [0.; 3],
        omega: [0.; 3],
        sequences: crate::player_entry::physics_sequences(sequences),
        admin_vision: false,
        change_no_draw: false,
        cloak_status: 0,
    }
}

pub(in crate::game_runtime) fn object_limits(max: usize) -> ObjectCodecLimits {
    ObjectCodecLimits {
        max_message_bytes: max,
        max_model_entries: 255,
        max_children: 128,
        max_restrictions: 1024,
        max_motion_commands: 32,
        max_string_bytes: 1024,
    }
}
pub(in crate::game_runtime) fn batch_limits(max: usize) -> BatchLimits {
    BatchLimits {
        max_messages: 4096,
        max_bytes: 64 * 1024 * 1024,
        max_message_bytes: max,
        max_string_bytes: 1024,
    }
}

pub(in crate::game_runtime) fn committed_state(
    saved: &ItemSaveV4,
    sequences: &Sequences,
) -> Result<EntryObjectState, String> {
    let mut state = contained_state(&saved.entity.state, sequences);
    match &saved.placement {
        bace_storage_codec::ItemPlacementV2::Contained { equipped: 0, .. } => {}
        bace_storage_codec::ItemPlacementV2::World(p) => {
            state.position = Some(bace_wire::WirePosition {
                cell: p.obj_cell_id,
                origin: [p.position_x, p.position_y, p.position_z],
                rotation: [p.rotation_w, p.rotation_x, p.rotation_y, p.rotation_z],
            });
        }
        _ => return Err("inventory description requires accepted placement/attachment".into()),
    }
    Ok(state)
}

/// ACE Player_Inventory.cs 1089 and 1445. Sound comes from the player,
/// after the physical transfer commits. Do not replay on bag rearrangements.
pub(super) fn placement_sound(
    completion: &InventoryCompletion,
    limits: &mut BatchLimits,
) -> Result<Option<ReplicationMessage>, String> {
    let op = &completion.work.operation;
    let sound_id = match op.request {
        InventoryRequest::Drop { item } if op.world_placement.is_some_and(|p| p.item == item) => {
            0x90
        }
        InventoryRequest::Move { item, .. } | InventoryRequest::Equip { item, .. }
            if op.ticket.proposal.changes.iter().any(|c| {
                c.after.id == item
                    && matches!(c.after.place, ItemPlace::Contained { .. })
                    && c.before
                        .as_ref()
                        .is_some_and(|b| b.place == ItemPlace::World)
            }) =>
        {
            0x8f
        }
        _ => return Ok(None),
    };
    let bytes = bace_wire::CombatEffect::Sound {
        object_id: op.binding.actor.0,
        sound_id,
        volume: 1.0,
    }
    .encode(0, limits.max_message_bytes)
    .map_err(|e| format!("inventory sound: {e:?}"))?;
    limits.max_messages = limits
        .max_messages
        .checked_sub(1)
        .ok_or("inventory sound count")?;
    limits.max_bytes = limits
        .max_bytes
        .checked_sub(bytes.len())
        .ok_or("inventory sound budget")?;
    Ok(Some(ReplicationMessage { queue: 10, bytes }))
}

// ACE 47edade3 Player_Inventory.cs:870,1391,2328,2524,2666,2980.
// Only these three operations supply WeenieError.AttunedItem.
fn rejection_code(action: InventoryRequest, cause: InventoryRejection) -> u32 {
    match (cause, action) {
        (
            InventoryRejection::Attuned,
            InventoryRequest::Move { .. }
            | InventoryRequest::Drop { .. }
            | InventoryRequest::SplitToWorld { .. },
        ) => bace_wire::WeenieError::AttunedItem as u32,
        _ => 0,
    }
}

#[cfg(test)]
mod tests;

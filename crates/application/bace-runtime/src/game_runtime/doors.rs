//! Authored door Use ingress and retained output. Door state stays on the
//! simulation owner; this adapter only submits requests and projects receipts.
use super::housing::containers::{ContainerOutput, Panel};
use super::*;
mod chests;
mod emotes;
use bace_gameplay_api::{ActionContext, DoorChange, DoorOutcome, DoorRejection, UseDoor};
use bace_simulation::{Command, DoorEvent};
use bace_types::EntityId;
use bace_wire::{GameActionEnvelope, InventoryAction};
#[cfg(test)]
mod tests;

pub(super) enum DoorIngress {
    Accepted,
    Blocked,
    Unsupported,
}

#[derive(Default)]
pub(super) struct DoorRuntime {
    outcome: Option<DoorOutcome>,
    event: Option<DoorEvent>,
    panel: Option<Job<Result<Panel, String>>>,
    #[cfg(test)]
    pub(super) accepted_physics: Option<(EntityId, bace_interactions::DoorPhysics)>,
}

impl GameRuntime {
    pub(in crate::game_runtime) fn handle_door_message(
        &mut self,
        key: SessionKey,
        message: &bace_transport::ReceivedMessage,
    ) -> Result<DoorIngress, String> {
        use bace_wire::opcode::{GameActionType as Op, GameMessageOpcode};
        if message
            .bytes
            .get(..4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes)
            != Some(GameMessageOpcode::GameAction.0)
        {
            return Ok(DoorIngress::Unsupported);
        }
        let envelope = GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
            .map_err(|error| error.to_string())?;
        if !matches!(envelope.action, Op::Use | Op::NoLongerViewingContents) {
            return Ok(DoorIngress::Unsupported);
        }
        let decoded = bace_wire::InventoryRequest::decode(
            envelope.action,
            envelope.payload,
            self.limits.message_bytes,
            0,
        )
        .map_err(|error| error.to_string())?;
        let (raw_target, close_only) = match decoded.action {
            InventoryAction::Use(id) => (id, false),
            InventoryAction::StopViewing(id) => (id, true),
            _ => return Ok(DoorIngress::Unsupported),
        };
        let door = EntityId(raw_target);
        let Some(world) = self.world.as_ref() else {
            return Ok(DoorIngress::Blocked);
        };
        let chest = world
            .regions
            .appraisal_source(door)
            .is_some_and(|w| w.weenie_type == 20);
        if !chest
            && (close_only
                || !world.regions.is_active_door(door)
                    && !world.regions.is_active_door_switch(door))
        {
            return Ok(DoorIngress::Unsupported);
        }
        let Some(session) = self.sessions.get(&key) else {
            return Ok(DoorIngress::Blocked);
        };
        let Some(loading) = &session.loading else {
            return Ok(DoorIngress::Blocked);
        };
        let binding = loading.loaded.binding;
        if self.draining
            || session.disconnected
            || session.terminated
            || !self.players.entered(binding.actor)
        {
            return Ok(DoorIngress::Blocked);
        }
        if binding.account != session.account.id || binding.session.0 != key.generation {
            return Err("door authenticated session binding".into());
        }
        let context = ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence: message.sequence,
        };
        let command = if chest {
            if !close_only && !self.visibility.service.knows(key, door) {
                return Ok(DoorIngress::Unsupported);
            }
            Command::UseChest {
                context,
                target: door,
                close_only,
            }
        } else {
            Command::UseDoor {
                context,
                request: UseDoor { door },
            }
        };
        match self.simulation.input().try_submit(command) {
            Ok(()) => {
                self.diagnostic(
                    "info",
                    "game.door_use_submitted",
                    &format!("actor {:#010x} door {:#010x}", binding.actor.0, door.0),
                );
                Ok(DoorIngress::Accepted)
            }
            Err(_) => Ok(DoorIngress::Blocked),
        }
    }

    pub(in crate::game_runtime) fn poll_doors(&mut self) -> Result<(), String> {
        let motion = self.poll_door_motion();
        let outcome = self.poll_door_outcome();
        motion.and(outcome)
    }

    fn poll_door_motion(&mut self) -> Result<(), String> {
        if self.doors.event.is_none() {
            self.doors.event = self.simulation.door_events().try_recv().ok();
        }
        if let Some(event) = self.doors.event {
            #[cfg(test)]
            if let Some(physics) = event.physics {
                self.doors.accepted_physics = Some((event.door, physics));
            }
            let projected_motion = event
                .switch_motion
                .map(|m| (m.forward, m.command, m.sequence));
            let door_update = event.motion.is_some() || event.physics.is_some();
            if (projected_motion.is_some() || door_update || event.locked.is_some())
                && !self.observer_room(1, 4096)
            {
                return Ok(());
            }
            let broadcast = if event.activated {
                self.world
                    .as_ref()
                    .and_then(|w| w.regions.appraisal_source(event.door))
                    .map(emotes::door_use)
                    .transpose()?
                    .flatten()
            } else {
                None
            };
            if door_update {
                match self.visibility.service.publish_door(event) {
                    Ok(()) => {}
                    Err(crate::visibility_service::VisibilityServiceError::Stale) => {
                        if self
                            .world
                            .as_ref()
                            .is_none_or(|w| !w.regions.is_active_door(event.door))
                        {
                            self.doors.event = None;
                        }
                        return Ok(());
                    }
                    Err(error) => return Err(format!("door state projection: {error:?}")),
                }
            }
            let mut messages = Vec::new();
            if let Some((forward, command, sequence)) = projected_motion {
                let view = bace_wire::MovementDescription {
                    autonomous: false,
                    motion_flags: 0,
                    current_style: event.style,
                    body: bace_wire::MotionBody::State {
                        state: bace_wire::InterpretedMotion {
                            current_style: Some(event.style),
                            forward_command: Some(forward),
                            commands: vec![bace_wire::MotionCommandItem {
                                raw_command: command,
                                sequence,
                                autonomous: false,
                                speed: 1.0,
                            }],
                            ..Default::default()
                        },
                        sticky_object: None,
                    },
                };
                let projected = match self
                    .visibility
                    .service
                    .project_object_motion(event.door, &view)
                {
                    Ok(projected) => projected,
                    Err(crate::visibility_service::VisibilityServiceError::Stale) => {
                        // The region may be admitted before its visibility
                        // source arrives. Retain the exact event until it does;
                        // discard only after that authored region retired.
                        if !self.world.as_ref().is_none_or(|world| {
                            world.regions.is_active_door(event.door)
                                || world.regions.is_active_door_switch(event.door)
                        }) {
                            self.doors.event = None;
                        }
                        return Ok(());
                    }
                    Err(error) => return Err(format!("door motion projection: {error:?}")),
                };
                messages.push(projected);
            }
            // ACE Door.Reset emits the Locked property when the reset timer
            // relocks a door. Send after its closing motion, if any.
            if let Some(locked) = event.locked {
                match self
                    .visibility
                    .service
                    .project_lock_change(event.door, locked)
                {
                    Ok(property) => messages.push(property),
                    Err(crate::visibility_service::VisibilityServiceError::Stale) => {
                        if self
                            .world
                            .as_ref()
                            .is_none_or(|w| !w.regions.is_active_door(event.door))
                        {
                            self.doors.event = None;
                        }
                        return Ok(());
                    }
                    Err(error) => return Err(format!("door reset projection: {error:?}")),
                }
            }
            messages.extend(broadcast);
            if !messages.is_empty() {
                self.retain_observer_messages(vec![(event.door, messages)])?;
            }
            self.doors.event = None;
        }
        Ok(())
    }

    fn poll_door_outcome(&mut self) -> Result<(), String> {
        let fresh = self.doors.outcome.is_none();
        if fresh {
            self.doors.outcome = self.simulation.door_outcomes().try_recv().ok();
        }
        let Some(outcome) = self.doors.outcome.as_ref() else {
            return Ok(());
        };
        let binding = bace_gameplay_api::CharacterBinding {
            actor: outcome.context.actor,
            account: outcome.context.account,
            session: outcome.context.session,
        };
        let Some(replica) = self.players.replication(binding.actor) else {
            self.doors.panel = None;
            self.doors.outcome = None;
            return Ok(());
        };
        let key = replica.key;
        if self.sessions.get(&key).is_none_or(|session| {
            session.disconnected || session.terminated || replica.binding != binding
        }) {
            self.doors.panel = None;
            self.doors.outcome = None;
            return Ok(());
        }
        // Notify the save scheduler once, even if the private panel awaits
        // replication capacity. The simulation already owns the new revision.
        if fresh
            && matches!(
                outcome.result,
                Ok(DoorChange::ChestView {
                    quest_stamped: true,
                    ..
                })
            )
        {
            self.online_saves
                .mark_dirty(binding.actor.0, self.last_elapsed)?;
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(());
        }
        let result = outcome.result;
        if let Ok(DoorChange::ChestView {
            chest,
            open,
            close_only,
            ..
        }) = result
        {
            return self.publish_chest_view(key, binding, chest, open, close_only);
        }
        let sequence = outcome.context.sequence;
        // GDLE's UseManager sends one NotifyUseDone for both completed and
        // cancelled world Uses. Error IDs follow ACE's WeenieError enum.
        let code = match result {
            Ok(_) => 0,
            Err(DoorRejection::OutOfRange) => 0x0498,
            Err(DoorRejection::MissingDoor) => 0x0037,
            Err(DoorRejection::Capacity) => 0x001d,
            Err(_) => 0x0036,
        };
        // ACE Door.ActOnUse sends the transient only to the issuer. Sound
        // originates at the door, even when a switch activated it remotely.
        use bace_replication::InventoryProjection as P;
        let locked = if let Ok(DoorChange::Locked { door }) = result {
            let sound = bace_wire::CombatEffect::Sound {
                object_id: door.0,
                sound_id: 0x94,
                volume: 1.,
            }
            .encode(1024, self.limits.message_bytes)
            .map_err(|e| e.to_string())?;
            if !self.observer_room(1, sound.len()) {
                return Ok(());
            }
            Some((door, sound))
        } else {
            None
        };
        let chest_message = matches!(result, Ok(DoorChange::ChestInUse));
        let text = if chest_message {
            "The chest is already in use by someone else!"
        } else if locked.as_ref().is_some_and(|(id, _)| {
            self.world
                .as_ref()
                .and_then(|w| w.regions.appraisal_source(*id))
                .is_some_and(|w| w.weenie_type == 20)
        }) {
            "The chest is locked!"
        } else {
            "The door is locked!"
        };
        let talk = match result {
            Ok(DoorChange::Motion {
                door,
                direct_front_open: true,
                open: true,
                ..
            }) => self
                .world
                .as_ref()
                .and_then(|world| world.regions.appraisal_source(door))
                .and_then(emotes::activation_talk),
            _ => None,
        };
        let mut steps = Vec::with_capacity(4);
        let remaining;
        match result {
            Ok(DoorChange::ChestQuestWait { seconds }) => {
                remaining = chests::remaining_message(seconds);
                chests::quest_feedback(&mut steps, Some(&remaining));
            }
            Ok(DoorChange::ChestQuestLimit) => chests::quest_feedback(&mut steps, None),
            _ => {
                if let Some(text) = talk {
                    steps.push(P::System {
                        text,
                        chat_type: bace_wire::ChatMessageType::Broadcast as u32,
                    });
                } else if locked.is_some() || chest_message {
                    steps.push(P::Social(bace_wire::SocialEvent::Transient(text)));
                }
            }
        }
        steps.push(P::Simple(bace_wire::SimpleGameEvent::UseDone(code)));
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("door use sequence owner absent")?;
        let batch = replica
            .events
            .project_inventory(
                binding,
                &steps,
                &mut replica.item_properties,
                bace_wire::ObjectCodecLimits {
                    max_message_bytes: self.limits.message_bytes,
                    max_model_entries: 255,
                    max_children: 255,
                    max_restrictions: 1024,
                    max_motion_commands: 4096,
                    max_string_bytes: 4096,
                },
                bace_replication::BatchLimits {
                    max_messages: self.limits.messages,
                    max_bytes: self.limits.message_bytes,
                    max_message_bytes: self.limits.message_bytes,
                    max_string_bytes: 4096,
                },
            )
            .map_err(|error| format!("door UseDone: {error:?}"))?;
        if let Some((door, bytes)) = locked {
            self.retain_observer_messages(vec![(
                door,
                vec![bace_replication::ReplicationMessage { queue: 10, bytes }],
            )])?;
        }
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        self.doors.outcome = None;
        self.diagnostic(
            if result.is_ok() { "info" } else { "warn" },
            "game.door_use_completed",
            &format!(
                "actor {:#010x}, action sequence {sequence}, result {result:?}, UseDone {code:#06x}",
                binding.actor.0,
            ),
        );
        Ok(())
    }
}

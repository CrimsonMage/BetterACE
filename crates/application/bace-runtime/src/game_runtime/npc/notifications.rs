//! Route accepted NPC effects through the existing private and visibility
//! output owners. See pinned ACE EmoteManager's Tell, PopUp, Say, TextDirect,
//! LocalBroadcast, PhysScript and Sound cases.
use super::*;
use bace_gameplay_api::NpcTextKind as Text;
use bace_replication::{BatchLimits, NpcPrivateEvent, ReplicationMessage};
use bace_wire::{ChatMessage, ChatMessageType, CombatEffect};

impl GameRuntime {
    pub(super) fn poll_npc_notifications(&mut self) -> Result<(), String> {
        for _ in 0..self.limits.work_per_poll {
            let Some(notification) = self.npc.notifications.front().cloned() else {
                break;
            };
            if !self.route_npc_notification(&notification)? {
                break;
            }
            self.acknowledge_npc_notification(&notification)?;
        }
        Ok(())
    }

    fn route_npc_notification(&mut self, notification: &NpcNotification) -> Result<bool, String> {
        let source = notification.context.source;
        let name = npc_name(&self.visibility.service, &self.npc, source);
        let message = match &notification.operation {
            NpcOperation::Text { kind, text, extent } => match kind {
                Text::Tell | Text::Popup | Text::Direct => {
                    return self.route_private_npc_text(
                        notification.context.target,
                        source,
                        *kind,
                        text,
                    );
                }
                Text::Say => {
                    let Some(sender_name) = name else {
                        return Ok(false);
                    };
                    let chat_type = ChatMessageType::Emote as u32;
                    let speech = if *extent > 0.0 {
                        ChatMessage::RangedSpeech {
                            text,
                            sender_name,
                            sender_id: source.0,
                            range: *extent,
                            chat_type,
                        }
                    } else {
                        ChatMessage::Speech {
                            text,
                            sender_name,
                            sender_id: source.0,
                            chat_type,
                        }
                    };
                    Self::npc_chat(speech)?
                }
                Text::Local => Self::npc_chat(ChatMessage::System {
                    text,
                    chat_type: ChatMessageType::Broadcast as u32,
                })?,
                Text::Log => {
                    self.diagnostic("info", "game.npc_script_log", text);
                    return Ok(true);
                }
                _ => {
                    if !self.npc.unsupported_notification {
                        self.diagnostic(
                            "warn",
                            "game.npc_notification_unsupported",
                            &format!("NPC notification kind {kind:?} has no audience adapter"),
                        );
                        self.npc.unsupported_notification = true;
                    }
                    return Ok(true);
                }
            },
            NpcOperation::Sound(sound_id) => self.npc_effect(CombatEffect::Sound {
                object_id: source.0,
                sound_id: *sound_id,
                volume: 1.0,
            })?,
            NpcOperation::Particle { script, extent } => self.npc_effect(CombatEffect::Script {
                object_id: source.0,
                script_id: *script,
                speed: *extent,
            })?,
            _ => return Err("non-notification NPC operation in outbox".into()),
        };
        if !self.observer_room(1, message.bytes.len()) {
            return Ok(false);
        }
        self.retain_observer_messages(vec![(source, vec![message])])?;
        Ok(true)
    }

    fn route_private_npc_text(
        &mut self,
        target: Option<EntityId>,
        source: EntityId,
        kind: Text,
        text: &str,
    ) -> Result<bool, String> {
        let Some(target) = target else {
            return Ok(true);
        };
        let Some(replica) = self.players.replication(target) else {
            return Ok(true);
        };
        let key = replica.key;
        if self
            .sessions
            .get(&key)
            .is_none_or(|s| s.disconnected || s.terminated)
        {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }
        let limits = BatchLimits {
            max_messages: 1,
            max_bytes: self.limits.message_bytes,
            max_message_bytes: self.limits.message_bytes,
            max_string_bytes: self.limits.message_bytes.min(u16::MAX as usize),
        };
        let message = if kind == Text::Direct {
            Self::npc_chat(ChatMessage::System {
                text,
                chat_type: ChatMessageType::Broadcast as u32,
            })?
        } else {
            let event = match kind {
                Text::Popup => NpcPrivateEvent::Popup(text),
                Text::Tell => {
                    let Some(name) = npc_name(&self.visibility.service, &self.npc, source) else {
                        return Ok(false);
                    };
                    NpcPrivateEvent::Tell { source, name, text }
                }
                _ => return Err("NPC private text kind".into()),
            };
            replica
                .events
                .project_npc_event(replica.binding, event, limits)
                .map_err(|error| format!("NPC private text projection: {error:?}"))?
        };
        if message.bytes.len() > limits.max_message_bytes {
            return Err("NPC private text exceeds message limit".into());
        }
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: vec![(message.queue, message.bytes)],
            });
        Ok(true)
    }

    fn npc_chat(chat: ChatMessage<'_>) -> Result<ReplicationMessage, String> {
        let bytes = chat
            .encode()
            .map_err(|error| format!("NPC chat projection: {error:?}"))?;
        Ok(ReplicationMessage { queue: 9, bytes })
    }

    fn npc_effect(&self, effect: CombatEffect<'_>) -> Result<ReplicationMessage, String> {
        let bytes = effect
            .encode(0, self.limits.message_bytes)
            .map_err(|error| format!("NPC effect projection: {error:?}"))?;
        Ok(ReplicationMessage { queue: 10, bytes })
    }
}

fn npc_name<'a>(
    visibility: &'a crate::visibility_service::VisibilityService,
    npc: &'a NpcRuntime,
    source: EntityId,
) -> Option<&'a str> {
    visibility.registered_object_name(source).or_else(|| {
        npc.definitions
            .get(&source)?
            .source
            .authored
            .properties
            .strings
            .iter()
            .find(|p| p.id == 1)
            .map(|p| p.value.as_str())
    })
}

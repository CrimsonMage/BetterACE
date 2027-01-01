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
            if let Some(audience) = &notification.audience {
                if let Some(binding) = audience.get(self.npc.audience_cursor) {
                    if !self.route_npc_audience_member(&notification, *binding)? {
                        break;
                    }
                    self.npc.audience_cursor += 1;
                    if self.npc.audience_cursor < audience.len() {
                        continue;
                    }
                }
            } else if !self.route_npc_notification(&notification)? {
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
                Text::Act
                | Text::World
                | Text::Admin
                | Text::FellowTell
                | Text::FellowBroadcast => {
                    return Err("NPC text missing its simulation audience".into());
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

    /// Process at most one binding per poll work unit. Preserve the cursor on
    /// backpressure and never advance a replacement session's event sequence.
    fn route_npc_audience_member(
        &mut self,
        notice: &NpcNotification,
        binding: bace_gameplay_api::CharacterBinding,
    ) -> Result<bool, String> {
        let Some(replica) = self.players.replication(binding.actor) else {
            return Ok(true);
        };
        let key = replica.key;
        if replica.binding != binding
            || self
                .sessions
                .get(&key)
                .is_none_or(|s| s.disconnected || s.terminated)
        {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }
        if matches!(notice.operation, NpcOperation::Barber) {
            return self.start_barber(key, binding);
        }
        let NpcOperation::Text { kind, text, .. } = &notice.operation else {
            return Err("NPC text audience on non-text operation".into());
        };
        let name = if *kind == Text::FellowTell {
            let Some(name) = npc_name(&self.visibility.service, &self.npc, notice.context.source)
            else {
                return Ok(false);
            };
            name
        } else {
            ""
        };
        let message = audience_message(
            *kind,
            name,
            text,
            &mut replica.events,
            binding,
            self.limits.message_bytes,
        )?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: vec![(message.queue, message.bytes)],
            });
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

    pub(super) fn npc_effect(
        &self,
        effect: CombatEffect<'_>,
    ) -> Result<ReplicationMessage, String> {
        let bytes = effect
            .encode(0, self.limits.message_bytes)
            .map_err(|error| format!("NPC effect projection: {error:?}"))?;
        Ok(ReplicationMessage { queue: 10, bytes })
    }
}

pub(super) fn npc_name<'a>(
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

// ACE 47edade3 Entity/Fellowship.cs:257–270, PlayerManager.cs:773–777,
// EmoteManager.cs:75–79,1491–1498 and ACE.Entity/Enum/Channel.cs.
fn audience_message(
    kind: Text,
    name: &str,
    text: &str,
    events: &mut bace_replication::EventSequencer,
    binding: bace_gameplay_api::CharacterBinding,
    max: usize,
) -> Result<ReplicationMessage, String> {
    let (channel, sender_name) = match kind {
        Text::World | Text::Act => {
            let chat_type = if kind == Text::World {
                ChatMessageType::WorldBroadcast
            } else {
                ChatMessageType::Broadcast
            };
            let message = GameRuntime::npc_chat(ChatMessage::System {
                text,
                chat_type: chat_type as u32,
            })?;
            return (message.bytes.len() <= max)
                .then_some(message)
                .ok_or_else(|| "NPC broadcast exceeds message limit".into());
        }
        Text::FellowTell => (0x0800, name),
        Text::FellowBroadcast => (0x0400_0000, ""),
        Text::Admin => (2, "EMOTE"),
        _ => return Err("unexpected NPC text audience".into()),
    };
    events
        .project_npc_event(
            binding,
            NpcPrivateEvent::Channel {
                channel,
                sender_name,
                text,
            },
            BatchLimits {
                max_messages: 1,
                max_bytes: max,
                max_message_bytes: max,
                max_string_bytes: max.min(u16::MAX as usize),
            },
        )
        .map_err(|e| format!("NPC channel projection: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_gameplay_api::{CharacterBinding, SessionId};
    use bace_replication::EventSequencer;

    #[test]
    fn npc_audience_packets_use_pinned_channels_and_sequencing() {
        let binding = CharacterBinding {
            actor: EntityId(0x50000001),
            account: bace_types::AccountId(1),
            session: SessionId(2),
        };
        let mut events = EventSequencer::new(binding, 7);
        for (kind, code) in [(Text::World, 0x14), (Text::Act, 0)] {
            let result = audience_message(kind, "Bob", "hi", &mut events, binding, 128).unwrap();
            assert_eq!(result.queue, 9);
            assert_eq!(
                result.bytes,
                [0xe0, 0xf7, 0, 0, 2, 0, b'h', b'i', code, 0, 0, 0]
            );
        }
        // ACE GameEventChannelBroadcast.cs: actor, sequence, event, channel,
        // WriteString16L(sender), WriteString16L(message).
        for (kind, channel, sender) in [
            (
                Text::FellowTell,
                0x800u32,
                &[3, 0, b'B', b'o', b'b', 0, 0, 0][..],
            ),
            (Text::FellowBroadcast, 0x4000000, &[0, 0, 0, 0][..]),
            (Text::Admin, 2, &[5, 0, b'E', b'M', b'O', b'T', b'E', 0][..]),
        ] {
            let seq = events.next_sequence();
            assert!(audience_message(kind, "Bob", "hi", &mut events, binding, 8).is_err());
            assert_eq!(events.next_sequence(), seq);
            let output = audience_message(kind, "Bob", "hi", &mut events, binding, 128).unwrap();
            let mut expected = vec![0xb0, 0xf7, 0, 0, 1, 0, 0, 0x50];
            expected.extend(seq.to_le_bytes());
            expected.extend([0x47, 1, 0, 0]);
            expected.extend(channel.to_le_bytes());
            expected.extend(sender);
            expected.extend([2, 0, b'h', b'i']);
            assert_eq!(output.bytes, expected);
        }
        assert_eq!(events.next_sequence(), 10);
    }
}

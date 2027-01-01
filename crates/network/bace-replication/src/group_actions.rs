//! Ordered group output. Encoding failure preserves the authoritative event counter.
use crate::{BatchLimits, EventSequencer, SessionBatch, SessionProjectionError};
use bace_gameplay_api::{CharacterBinding, social::SocialEvent};
use bace_wire::{GroupEvent, SocialCodecLimits};
impl EventSequencer {
    pub fn project_group_event(
        &mut self,
        binding: CharacterBinding,
        event: &SocialEvent,
        limits: BatchLimits,
    ) -> Result<SessionBatch, SessionProjectionError> {
        self.check_binding(binding)?;
        let wire_limits = SocialCodecLimits {
            max_message_bytes: limits.max_message_bytes,
            max_entries: 4096,
            max_filters: 4,
            max_string_bytes: limits.max_string_bytes,
        };
        let fellowship;
        let allegiance;
        let mut announce = false;
        let event = match event {
            SocialEvent::Fellowship {
                recipients,
                snapshot,
                announce_lock,
            } => {
                if !recipients.contains(&binding.actor) {
                    return Err(SessionProjectionError::WrongBinding);
                }
                announce = *announce_lock;
                fellowship = crate::group_profile::fellowship(snapshot)?;
                GroupEvent::Fellowship(&fellowship)
            }
            SocialEvent::FellowshipLeft {
                recipients,
                actor,
                dismissed,
                disbanded,
            } => {
                if !recipients.contains(&binding.actor) {
                    return Err(SessionProjectionError::WrongBinding);
                }
                if *disbanded {
                    GroupEvent::FellowDisband
                } else if *dismissed {
                    GroupEvent::FellowDismiss(actor.0)
                } else {
                    GroupEvent::FellowQuit(actor.0)
                }
            }
            SocialEvent::Allegiance {
                recipient,
                profile,
                info_response,
            } => {
                if *recipient != binding.actor {
                    return Err(SessionProjectionError::WrongBinding);
                }
                allegiance = crate::group_profile::allegiance(profile)?;
                if *info_response {
                    GroupEvent::AllegianceInfo {
                        subject: profile.subject.0,
                        profile: &allegiance,
                    }
                } else {
                    GroupEvent::Allegiance {
                        rank: profile.rank,
                        profile: &allegiance,
                    }
                }
            }
            SocialEvent::NpcQuestion {
                binding: recipient,
                token,
                text,
            } => {
                if recipient != &binding {
                    return Err(SessionProjectionError::WrongBinding);
                }
                match text {
                    Some(text) => GroupEvent::Confirmation {
                        kind: 7,
                        token: *token,
                        text,
                    },
                    None => GroupEvent::ConfirmationDone {
                        kind: 7,
                        token: *token,
                    },
                }
            }
            SocialEvent::Confirmation {
                recipient,
                kind,
                token,
                text,
            } => {
                if *recipient != binding.actor {
                    return Err(SessionProjectionError::WrongBinding);
                }
                GroupEvent::Confirmation {
                    kind: *kind,
                    token: *token,
                    text,
                }
            }
            _ => return Err(SessionProjectionError::InvalidProjection),
        };
        let mut next = self.next;
        let mut messages = Vec::new();
        let mut total = 0;
        if announce {
            // ACE 47edade3 Fellowship.SendBroadcastAndUpdate. Report the actual
            // AddSeconds(600) limit enforced by both servers.
            let broadcast = bace_wire::SocialEvent::ChannelBroadcast {
                channel: 0x0400_0000,
                sender_name: "",
                text: "Your fellowship is now locked.  You may not recruit new members.  If you leave the fellowship, you have 10 minutes to be recruited back into the fellowship.",
            }.encode(binding.actor.0, next, wire_limits)?;
            crate::session_output::push(&mut messages, &mut total, 9, broadcast, limits)?;
            next = next.wrapping_add(1);
        }
        let bytes = event.encode(binding.actor.0, next, wire_limits)?;
        crate::session_output::push(&mut messages, &mut total, 9, bytes, limits)?;
        // Pinned ACE sends Update and UpdateDone together. Neither the
        // counter nor a partial reply may escape if the second push fails.
        next = next.wrapping_add(1);
        if matches!(event, GroupEvent::Allegiance { .. }) {
            let done = GroupEvent::AllegianceDone(0).encode(binding.actor.0, next, wire_limits)?;
            crate::session_output::push(&mut messages, &mut total, 9, done, limits)?;
            next = next.wrapping_add(1);
        }
        if matches!(event, GroupEvent::ConfirmationDone { kind: 7, .. }) {
            // ConfirmationManager.EnqueueAbort follows the dismissal with SendMessage.
            let message = bace_wire::ChatMessage::System {
                text: "You waited too long to answer the question!",
                chat_type: 0,
            }
            .encode()?;
            crate::session_output::push(&mut messages, &mut total, 9, message, limits)?;
        }
        self.next = next;
        Ok(SessionBatch { binding, messages })
    }
}

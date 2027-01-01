//! Bind retail roster selections to the exact list the authenticated peer saw.
use super::*;
use crate::game_login::RosterChange;
use bace_wire::{CharacterLifecycleAction, CharacterReply, opcode::CharacterError};

impl GameRuntime {
    pub(in crate::game_runtime) fn handle_roster_action(
        &mut self,
        key: SessionKey,
        action: CharacterLifecycleAction,
    ) -> bool {
        if self.login_busy_for(key) || self.login_queue.iter().any(|(queued, _)| *queued == key) {
            return false;
        }
        let session = &self.sessions[&key];
        let request = if self.draining || session.loading.is_some() {
            Err(CharacterError::EnterGameCouldntPlaceCharacter)
        } else if !self.shard.accepts(session.account.access_level) {
            Err(CharacterError::LogonServerFull)
        } else {
            match action {
                CharacterLifecycleAction::Delete { account, slot }
                    if account == session.account.name.as_str() =>
                {
                    Ok(RosterChange::Delete { index: slot })
                }
                CharacterLifecycleAction::Delete { .. } => Err(CharacterError::Delete),
                CharacterLifecycleAction::Restore { character_id } => {
                    Ok(RosterChange::Restore { character_id })
                }
                _ => unreachable!("matched roster action"),
            }
        };
        match request {
            Ok(request) => {
                let now = self
                    .clock
                    .unix_seconds()
                    .saturating_add(self.last_elapsed.as_secs());
                self.login_queue
                    .push_back((key, PlayerIoAction::ChangeRoster(request, now)));
                true
            }
            Err(error) if self.network_output.len() < self.limits.messages => {
                let bytes = CharacterReply::Error(error)
                    .encode()
                    .expect("constant roster response");
                self.network_output.push_back(NetworkCommand::Send {
                    key,
                    queue: 9,
                    bytes,
                });
                true
            }
            Err(_) => false,
        }
    }
}

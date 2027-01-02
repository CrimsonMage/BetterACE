//! Bounded lifecycle ingress. Unaccepted unsupported packets close only their
//! peer; accepted gameplay and durable receipts remain with their actual owners.
use super::*;
use crate::authentication_pool::{
    AuthenticationCompletion, AuthenticationFailure, AuthenticationJob,
};
use bace_wire::{CharacterLifecycleAction, CharacterLifecycleRequest};
use std::sync::mpsc::{TryRecvError, TrySendError};
mod retained;
use retained::{drive_retained_ingress, event_bytes};
#[cfg(test)]
mod tests;

impl GameRuntime {
    pub(super) fn poll_ingress(&mut self) -> Result<(), String> {
        self.poll_command_results()?;
        self.poll_authentication()?;
        for _ in 0..self.limits.work_per_poll {
            if self.input.len() >= self.limits.messages
                || self.input_bytes >= self.limits.message_bytes
            {
                break;
            }
            let Ok(event) = self.network.events().try_recv() else {
                break;
            };
            if let NetworkEvent::Message { key, message } = &event
                && let Ok(action) =
                    bace_wire::GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
                && matches!(
                    action.action,
                    bace_wire::opcode::GameActionType::Use
                        | bace_wire::opcode::GameActionType::GetAndWieldItem
                        | bace_wire::opcode::GameActionType::IdentifyObject
                        | bace_wire::opcode::GameActionType::QueryHealth
                        | bace_wire::opcode::GameActionType::QueryItemMana
                )
            {
                self.diagnostic(
                    "info",
                    "game.action_received",
                    &format!(
                        "session {} generation {}: queue {}, message sequence {}, action {:#06x}, staff phase {:?}, inventory pending {}",
                        key.id,
                        key.generation,
                        message.queue,
                        message.sequence,
                        action.action.0,
                        self.staff_pending_phase(*key),
                        self.inventory_ingress_blocked(*key),
                    ),
                );
            }
            let size = event_bytes(&event);
            self.input_bytes = self
                .input_bytes
                .checked_add(size)
                .ok_or("network retained byte overflow")?;
            self.input.push_back(event);
            // One bounded network message may cross the aggregate high-water;
            // retain it and stop reads rather than dropping an accepted payload.
        }
        let mut input = std::mem::take(&mut self.input);
        // No lifecycle completion can release a slot during this pass.
        // Count only on first selection and charge each new load below.
        let mut loading = None;
        let consumed = drive_retained_ingress(
            &mut input,
            self.limits.work_per_poll,
            self.limits.message_bytes,
            |event| {
                self.handle_event_inner(event, &mut loading)
                    .map_err(Box::new)
            },
        );
        self.input = input;
        self.input_bytes -= consumed;
        Ok(())
    }
    fn poll_command_results(&mut self) -> Result<(), String> {
        for _ in 0..self.limits.work_per_poll {
            if self.reliable_admissions.len() >= self.limits.messages {
                break;
            }
            let result = match self.network.try_command_result() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return Err("network command result lane closed before game drain".into());
                }
            };
            if let Err(result) = self.handle_event_inner(result, &mut None) {
                // The reservation above covers the result types today. Retain
                // the exact local result if a handler adds another fence.
                self.input.push_front(result);
                break;
            }
        }
        Ok(())
    }
    pub(super) fn poll_authentication(&mut self) -> Result<(), String> {
        if self.pending_auth.is_none() {
            let mut future = std::pin::pin!(self.authentication.next());
            if let Poll::Ready(result) = future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
            {
                self.pending_auth = result;
            }
        }
        let Some(completion) = self.pending_auth.take() else {
            return Ok(());
        };
        let AuthenticationCompletion { key, result } = completion;
        if self.auth_cancelled.remove(&key) {
            self.auth_inflight.remove(&key);
            return Ok(());
        }
        if self.network_output.len() >= self.limits.messages || self.players.io_busy() {
            self.pending_auth = Some(AuthenticationCompletion { key, result });
            return Ok(());
        }
        self.auth_inflight.remove(&key);
        match result {
            Ok(account) => {
                if self.draining || self.sessions.len() >= self.limits.sessions {
                    self.network_output
                        .push_back(NetworkCommand::Terminate { key });
                    return Ok(());
                }
                if let Err(error) = self.players.authenticated(key, &account) {
                    self.pending_auth = Some(AuthenticationCompletion {
                        key,
                        result: Ok(account),
                    });
                    return Err(error);
                }
                self.network_output
                    .push_back(NetworkCommand::Authenticated {
                        key,
                        account_id: account.id,
                    });
                self.sessions.insert(
                    key,
                    Session {
                        account,
                        connected: false,
                        closing: false,
                        terminated: false,
                        disconnected: false,
                        loading: None,
                        failure: None,
                    },
                );
            }
            Err(AuthenticationFailure::Banned {
                seconds_remaining,
                reason,
            }) => {
                let bytes = bace_wire::AccountControl::Banned {
                    seconds_remaining,
                    reason: Some(&reason),
                }
                .encode();
                match bytes {
                    Ok(bytes) => self
                        .network_output
                        .push_back(NetworkCommand::RejectBanned { key, bytes }),
                    Err(_) => self
                        .network_output
                        .push_back(NetworkCommand::Terminate { key }),
                }
            }
            Err(_) => self
                .network_output
                .push_back(NetworkCommand::Terminate { key }),
        }
        Ok(())
    }
    #[expect(
        clippy::result_large_err,
        reason = "internal no-allocation routing retains the exact bounded event; public ownership boundary boxes rejection"
    )]
    fn handle_event_inner(
        &mut self,
        event: NetworkEvent,
        loading: &mut Option<usize>,
    ) -> Result<(), NetworkEvent> {
        match event {
            NetworkEvent::ReliableBatchAdmission {
                key,
                correlation,
                result,
            } => {
                use crate::network::ReliableBatchResult;
                if result == ReliableBatchResult::Backpressure
                    && (self.defer_visibility_batch(key, correlation)
                        || self.defer_observer_batch(key, correlation))
                {
                    return Ok(());
                }
                let accepted = result == ReliableBatchResult::Accepted;
                if self.accept_ddd_admission(key, correlation, accepted) {
                    return Ok(());
                }
                if self.reliable_admissions.len() >= self.limits.messages {
                    return Err(NetworkEvent::ReliableBatchAdmission {
                        key,
                        correlation,
                        result,
                    });
                }
                self.reliable_admissions
                    .push_back((key, correlation, accepted));
                Ok(())
            }
            NetworkEvent::Login { key, request } => {
                if self.draining {
                    if self.network_output.len() >= self.limits.messages {
                        return Err(NetworkEvent::Login { key, request });
                    }
                    self.network_output
                        .push_back(NetworkCommand::Terminate { key });
                    return Ok(());
                }
                if self.auth_inflight.len() >= self.limits.sessions {
                    return Err(NetworkEvent::Login { key, request });
                }
                match self
                    .authentication
                    .try_submit(AuthenticationJob { key, request })
                {
                    Ok(()) => {
                        self.auth_inflight.insert(key);
                        Ok(())
                    }
                    Err(error) => {
                        let job = error.into_inner();
                        Err(NetworkEvent::Login {
                            key: job.key,
                            request: job.request,
                        })
                    }
                }
            }
            NetworkEvent::Connected { key } => {
                let Some(session) = self.sessions.get_mut(&key) else {
                    return Err(NetworkEvent::Connected { key });
                };
                if !session.connected && !self.shard.accepts(session.account.access_level) {
                    if self.network_output.len() >= self.limits.messages {
                        return Err(NetworkEvent::Connected { key });
                    }
                    let bytes = bace_wire::CharacterReply::Error(
                        bace_wire::opcode::CharacterError::LogonServerFull,
                    )
                    .encode()
                    .expect("constant source response");
                    self.network_output
                        .push_back(NetworkCommand::TerminateAfterFlush {
                            key,
                            queue: 9,
                            bytes,
                        });
                    session.connected = true;
                    session.closing = true;
                    session.terminated = true;
                    return Ok(());
                }
                if !session.connected {
                    session.connected = true;
                    self.login_queue.push_back((key, PlayerIoAction::Roster));
                }
                Ok(())
            }
            NetworkEvent::Message { key, message } => {
                // Termination can overtake a blocked request. Once its exact
                // generation is gone it cannot become deliverable on retry.
                if !self.sessions.contains_key(&key) && !self.auth_inflight.contains(&key) {
                    return Ok(());
                }
                // Transport orders complete messages across queues. A retry
                // from before this selection cannot address the new owner.
                if self
                    .players
                    .precedes_character_selection(key, message.sequence)
                {
                    return Ok(());
                }
                match self.handle_ddd_message(key, &message) {
                    Ok(ddd::DddIngress::Accepted) => return Ok(()),
                    Ok(ddd::DddIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(ddd::DddIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .ok_or_else(|| NetworkEvent::Message {
                                key,
                                message: message.clone(),
                            })?
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_portal_control(key, &message) {
                    Ok(progression::ProgressionIngress::Accepted) => return Ok(()),
                    Ok(progression::ProgressionIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(progression::ProgressionIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_ping_message(key, &message) {
                    Ok(ping::PingIngress::Accepted | ping::PingIngress::Dropped) => {
                        return Ok(());
                    }
                    Ok(ping::PingIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(ping::PingIngress::Unsupported) => {}
                    Err(error) => {
                        if let Some(session) = self.sessions.get_mut(&key) {
                            session.failure = Some(error);
                        }
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                let Some(session) = self.sessions.get(&key) else {
                    return Err(NetworkEvent::Message { key, message });
                };
                if session.terminated || self.draining || self.logoff_requested.contains(&key) {
                    return Ok(());
                }
                if message.bytes.starts_with(
                    &bace_wire::opcode::GameMessageOpcode::ForceObjectDescSend
                        .0
                        .to_le_bytes(),
                ) {
                    return match self.handle_object_description_request(key, &message.bytes) {
                        Ok(true) => Ok(()),
                        Ok(false) => Err(NetworkEvent::Message { key, message }),
                        Err(error) => {
                            self.diagnostic("warn", "game.object_description_request", &error);
                            Ok(())
                        }
                    };
                }
                // ACE accepts GameAction only after the selected character has
                // reached WorldConnected. A retail client can send one while our
                // asynchronous load is still running. Retain its reliable input
                // until the entered receipt, then route it through the ordinary
                // action owners with the original sequence and bounds intact.
                if self.entry_pending.contains(&key)
                    && session.failure.is_none()
                    && bace_wire::GameActionEnvelope::decode(
                        &message.bytes,
                        self.limits.message_bytes,
                    )
                    .is_ok()
                {
                    if self.deferred_entry_actions.insert(key) {
                        let action = u32::from_le_bytes(
                            message.bytes[8..12].try_into().expect("decoded action"),
                        );
                        self.diagnostic(
                            "info",
                            "game.entry_action_deferred",
                            &format!(
                                "session {} generation {}: action {action:#010x} waiting for world entry",
                                key.id, key.generation
                            ),
                        );
                    }
                    return Err(NetworkEvent::Message { key, message });
                }
                match self.handle_movement_message(key, &message) {
                    Ok(movement::MovementIngress::Accepted) => return Ok(()),
                    Ok(movement::MovementIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(movement::MovementIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_creation_message(key, &message) {
                    Ok(creation::CreationIngress::Accepted) => return Ok(()),
                    Ok(creation::CreationIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(creation::CreationIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_combat_message(key, &message) {
                    Ok(movement::MovementIngress::Accepted) => return Ok(()),
                    Ok(movement::MovementIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(movement::MovementIngress::Unsupported) => {}
                    Err(error) => {
                        self.failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                let session = self.sessions.get(&key).expect("retained session");
                if session.failure.is_some()
                    || (self.social_ingress_blocked(key) || self.staff_ingress_blocked(key))
                    || self.progression_ingress_blocked(key)
                    || self.inventory_ingress_blocked(key)
                    || self.vendor_ingress_blocked(key)
                    || self.housing.blocks(key)
                    || self.crafting_ingress_blocked(key)
                    || self.skill_device_ingress_blocked(key)
                    || self.attribute_transfer_ingress_blocked(key)
                    || self.pet_ingress_blocked(key)
                    || self.creation_ingress_blocked(key)
                    || self.magic_blocks_message(key, &message)
                    || self.combat_ingress_blocked(key)
                    || self.npc_session_pending(key)
                    || self.death_session_pending(key)
                    || self.corpse_access_ingress_blocked(key)
                    || self.recall_ingress_blocked(key)
                {
                    return Err(NetworkEvent::Message { key, message });
                }
                match self.check_owned_action(key, &message) {
                    Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                    Ok(inventory::InventoryIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(inventory::InventoryIngress::Unsupported) => {}
                    Err(error) => {
                        self.failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_recall_message(key, &message) {
                    Ok(progression::ProgressionIngress::Accepted) => return Ok(()),
                    Ok(progression::ProgressionIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(progression::ProgressionIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_magic_message(key, &message) {
                    Ok(magic::MagicIngress::Accepted) => return Ok(()),
                    Ok(magic::MagicIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(magic::MagicIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_binding_message(key, &message) {
                    Ok(progression::ProgressionIngress::Accepted) => return Ok(()),
                    Ok(progression::ProgressionIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(progression::ProgressionIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_authored_portal_message(key, &message) {
                    Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                    Ok(inventory::InventoryIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(inventory::InventoryIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_corpse_use_message(key, &message) {
                    Ok(progression::ProgressionIngress::Accepted) => return Ok(()),
                    Ok(progression::ProgressionIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(progression::ProgressionIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_housing_message(key, &message) {
                    Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                    Ok(inventory::InventoryIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(inventory::InventoryIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_vendor_message(key, &message) {
                    Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                    Ok(inventory::InventoryIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(inventory::InventoryIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_chess_message(key, &message) {
                    Ok(doors::DoorIngress::Accepted) => return Ok(()),
                    Ok(doors::DoorIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(doors::DoorIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                match self.handle_door_message(key, &message) {
                    Ok(doors::DoorIngress::Accepted) => return Ok(()),
                    Ok(doors::DoorIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(doors::DoorIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                for handler in [
                    Self::handle_book_message,
                    Self::handle_exchange_message,
                    Self::handle_npc_message,
                ] {
                    match handler(self, key, &message) {
                        Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                        Ok(inventory::InventoryIngress::Blocked) => {
                            return Err(NetworkEvent::Message { key, message });
                        }
                        Ok(inventory::InventoryIngress::Unsupported) => {}
                        Err(error) => {
                            self.sessions
                                .get_mut(&key)
                                .expect("retained session")
                                .failure = Some(error);
                            return Err(NetworkEvent::Message { key, message });
                        }
                    }
                }
                match self.handle_appraisal_message(key, &message) {
                    Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                    Ok(inventory::InventoryIngress::Blocked) => {
                        return Err(NetworkEvent::Message { key, message });
                    }
                    Ok(inventory::InventoryIngress::Unsupported) => {}
                    Err(error) => {
                        self.sessions
                            .get_mut(&key)
                            .expect("retained session")
                            .failure = Some(error);
                        return Err(NetworkEvent::Message { key, message });
                    }
                }
                let decoded = CharacterLifecycleRequest::decode(
                    &message.bytes,
                    self.limits.message_bytes,
                    1024,
                );
                if matches!(
                    decoded.as_ref().map(|request| &request.action),
                    Ok(CharacterLifecycleAction::EnterWorld { .. })
                ) && self
                    .dat
                    .as_ref()
                    .is_some_and(|dat| !dat.ready_for_world(key))
                {
                    return match self.reject_ddd(key, "DAT negotiation is not complete") {
                        Ok(ddd::DddIngress::Accepted) => Ok(()),
                        Ok(ddd::DddIngress::Blocked) => Err(NetworkEvent::Message { key, message }),
                        Ok(ddd::DddIngress::Unsupported) | Err(_) => {
                            Err(NetworkEvent::Message { key, message })
                        }
                    };
                }
                let session = self.sessions.get(&key).expect("retained session");
                match decoded.map(|r| r.action) {
                    Ok(CharacterLifecycleAction::EnterWorldRequest) => {
                        if self.network_output.len() >= self.limits.messages {
                            return Err(NetworkEvent::Message { key, message });
                        }
                        let bytes = bace_wire::CharacterReply::WorldServerReady
                            .encode()
                            .expect("constant source response");
                        self.network_output.push_back(NetworkCommand::Send {
                            key,
                            queue: 9,
                            bytes,
                        });
                        self.diagnostic(
                            "info",
                            "game.world_server_ready",
                            &format!(
                                "session {} generation {}: reply queued",
                                key.id, key.generation
                            ),
                        );
                        Ok(())
                    }
                    Ok(CharacterLifecycleAction::EnterWorld {
                        character_id,
                        account,
                    }) => {
                        if !self.shard.accepts(session.account.access_level) {
                            if self.network_output.len() >= self.limits.messages {
                                return Err(NetworkEvent::Message { key, message });
                            }
                            let bytes = bace_wire::CharacterReply::Error(
                                bace_wire::opcode::CharacterError::LogonServerFull,
                            )
                            .encode()
                            .expect("constant source response");
                            self.network_output
                                .push_back(NetworkCommand::TerminateAfterFlush {
                                    key,
                                    queue: 9,
                                    bytes,
                                });
                            let session = self.sessions.get_mut(&key).expect("matched session");
                            session.terminated = true;
                            session.closing = true;
                            return Ok(());
                        }
                        let occupied = loading.get_or_insert_with(|| self.loading_count());
                        if self.draining
                            || *occupied >= self.limits.loading
                            || session.loading.is_some()
                            || self.login_queue.iter().any(|(k, _)| *k == key)
                            || self.login_busy_for(key)
                        {
                            return Err(NetworkEvent::Message { key, message });
                        }
                        if account != session.account.name.as_str() {
                            self.sessions.get_mut(&key).expect("session").failure =
                                Some("character account mismatch".into());
                            return Ok(());
                        }
                        self.login_queue
                            .push_back((key, PlayerIoAction::Load(character_id)));
                        self.players
                            .record_character_selection(key, message.sequence);
                        *occupied += 1;
                        self.entry_pending.insert(key);
                        self.diagnostic(
                            "info",
                            "game.enter_world_request",
                            &format!(
                                "session {} generation {}: character {character_id:#010x} accepted",
                                key.id, key.generation
                            ),
                        );
                        Ok(())
                    }
                    Ok(
                        action @ (CharacterLifecycleAction::Delete { .. }
                        | CharacterLifecycleAction::Restore { .. }),
                    ) => {
                        if !self.handle_roster_action(key, action) {
                            return Err(NetworkEvent::Message { key, message });
                        }
                        Ok(())
                    }
                    Ok(CharacterLifecycleAction::LogOff) => {
                        if !session
                            .loading
                            .as_ref()
                            .is_some_and(|loading| loading.phase == lifecycle::Phase::Entered)
                        {
                            return Ok(());
                        }
                        self.diagnostic(
                            "info",
                            "game.logoff_request",
                            &format!(
                                "session {} generation {}: client requested logoff",
                                key.id, key.generation
                            ),
                        );
                        self.logoff_requested.insert(key);
                        Ok(())
                    }
                    _ => match self.handle_progression_message(key, &message) {
                        Ok(progression::ProgressionIngress::Accepted) => Ok(()),
                        Ok(progression::ProgressionIngress::Blocked) => {
                            Err(NetworkEvent::Message { key, message })
                        }
                        Err(error) => {
                            self.sessions.get_mut(&key).expect("session").failure = Some(error);
                            Err(NetworkEvent::Message { key, message })
                        }
                        Ok(progression::ProgressionIngress::Unsupported) => {
                            match self.handle_social_message(key, &message) {
                                Ok(social::SocialIngress::Accepted) => Ok(()),
                                Ok(social::SocialIngress::Blocked) => {
                                    Err(NetworkEvent::Message { key, message })
                                }
                                Ok(social::SocialIngress::Unsupported) => {
                                    match self.handle_pet_message(key, &message) {
                                        Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                                        Ok(inventory::InventoryIngress::Blocked) => {
                                            return Err(NetworkEvent::Message { key, message });
                                        }
                                        Ok(inventory::InventoryIngress::Unsupported) => {}
                                        Err(error) => {
                                            self.sessions.get_mut(&key).expect("session").failure =
                                                Some(error);
                                            return Err(NetworkEvent::Message { key, message });
                                        }
                                    }
                                    match self.handle_attribute_transfer_message(key, &message) {
                                        Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                                        Ok(inventory::InventoryIngress::Blocked) => {
                                            return Err(NetworkEvent::Message { key, message });
                                        }
                                        Ok(inventory::InventoryIngress::Unsupported) => {}
                                        Err(error) => {
                                            self.sessions.get_mut(&key).expect("session").failure =
                                                Some(error);
                                            return Err(NetworkEvent::Message { key, message });
                                        }
                                    }
                                    match self.handle_inventory_message(key, &message) {
                                        Ok(inventory::InventoryIngress::Accepted) => Ok(()),
                                        Ok(inventory::InventoryIngress::Blocked) => {
                                            Err(NetworkEvent::Message { key, message })
                                        }
                                        Ok(inventory::InventoryIngress::Unsupported) => {
                                            match self.handle_skill_device_message(key, &message) {
                                                Ok(inventory::InventoryIngress::Accepted) => Ok(()),
                                                Ok(inventory::InventoryIngress::Blocked) => {
                                                    Err(NetworkEvent::Message { key, message })
                                                }
                                                Err(error) => {
                                                    if let Some(s) = self.sessions.get_mut(&key) {
                                                        s.failure = Some(error);
                                                    }
                                                    Err(NetworkEvent::Message { key, message })
                                                }
                                                Ok(inventory::InventoryIngress::Unsupported) => {
                                                    match self.handle_healing_kit_message(key, &message) {
                                                Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                                                Ok(inventory::InventoryIngress::Blocked) => return Err(NetworkEvent::Message { key, message }),
                                                Ok(inventory::InventoryIngress::Unsupported) => {},
                                                Err(error) => {
                                                    self.sessions.get_mut(&key).expect("session").failure = Some(error);
                                                    return Err(NetworkEvent::Message { key, message });
                                                }
                                            }
                                                    match self.handle_mana_stone_message(key, &message) {
                                                Ok(inventory::InventoryIngress::Accepted) => return Ok(()),
                                                Ok(inventory::InventoryIngress::Blocked) => return Err(NetworkEvent::Message { key, message }),
                                                Ok(inventory::InventoryIngress::Unsupported) => {},
                                                Err(error) => {
                                                    self.sessions.get_mut(&key).expect("session").failure = Some(error);
                                                    return Err(NetworkEvent::Message { key, message });
                                                }
                                            }
                                                    match self
                                                        .handle_crafting_message(key, &message)
                                                    {
                                                        Ok(crafting::CraftingIngress::Accepted) => {
                                                            Ok(())
                                                        }
                                                        Ok(crafting::CraftingIngress::Blocked) => {
                                                            Err(NetworkEvent::Message {
                                                                key,
                                                                message,
                                                            })
                                                        }
                                                        Ok(
                                                            crafting::CraftingIngress::Unsupported,
                                                        ) => {
                                                            let opcode =
                                                                message.bytes.get(..4).map_or_else(
                                                                    || "short message".to_owned(),
                                                                    |bytes| {
                                                                        format!(
                                                                    "{:#010x}",
                                                                    u32::from_le_bytes(
                                                                        bytes.try_into().expect(
                                                                            "checked opcode"
                                                                        )
                                                                    )
                                                                )
                                                                    },
                                                                );
                                                            let action = if message.bytes.get(..4)
                                                        == Some(
                                                            &bace_wire::opcode::GameMessageOpcode::GameAction
                                                                .0
                                                                .to_le_bytes(),
                                                        ) {
                                                        message.bytes.get(8..12).map(|bytes| {
                                                            format!(
                                                                ", action {:#010x}",
                                                                u32::from_le_bytes(
                                                                    bytes.try_into().expect("checked action")
                                                                )
                                                            )
                                                        })
                                                    } else {
                                                        None
                                                    };
                                                            // ACE InboundMessageManager.HandleClientMessage
                                                            // warns on an unhandled opcode and leaves
                                                            // the authenticated session connected. An
                                                            // unknown GameActionType follows the same
                                                            // rule in HandleGameAction.
                                                            self.diagnostic(
                                                        "warn",
                                                        "game.unsupported_message",
                                                        &format!(
                                                            "session {} generation {}: queue {}, opcode {opcode}{}; ignored",
                                                            key.id, key.generation, message.queue,
                                                            action.as_deref().unwrap_or("")
                                                        ),
                                                    );
                                                            Ok(())
                                                        }
                                                        Err(error) => {
                                                            self.sessions
                                                                .get_mut(&key)
                                                                .expect("session")
                                                                .failure = Some(error);
                                                            Err(NetworkEvent::Message {
                                                                key,
                                                                message,
                                                            })
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        Err(error) => {
                                            self.sessions.get_mut(&key).expect("session").failure =
                                                Some(error);
                                            Err(NetworkEvent::Message { key, message })
                                        }
                                    }
                                }
                                Err(error) => {
                                    self.sessions.get_mut(&key).expect("session").failure =
                                        Some(error);
                                    Err(NetworkEvent::Message { key, message })
                                }
                            }
                        }
                    },
                }
            }
            NetworkEvent::Terminated { key, reason } => {
                self.logoff_requested.remove(&key);
                self.entry_pending.remove(&key);
                self.deferred_entry_actions.remove(&key);
                let pending: Vec<_> = [
                    ("social", self.social_ingress_blocked(key)),
                    ("staff", self.staff_ingress_blocked(key)),
                    ("progression", self.progression_ingress_blocked(key)),
                    ("inventory", self.inventory_ingress_blocked(key)),
                    ("vendor", self.vendor_ingress_blocked(key)),
                    ("crafting", self.crafting_ingress_blocked(key)),
                    ("skill device", self.skill_device_ingress_blocked(key)),
                    (
                        "attribute transfer",
                        self.attribute_transfer_ingress_blocked(key),
                    ),
                    ("pet", self.pet_ingress_blocked(key)),
                    ("creation", self.creation_ingress_blocked(key)),
                    ("magic", self.magic_ingress_blocked(key)),
                    ("combat", self.combat_ingress_blocked(key)),
                    ("NPC", self.npc_session_pending(key)),
                    ("movement", self.movement_pending(key)),
                    ("portal", self.portal_session_pending(key)),
                    ("death", self.death_session_pending(key)),
                    ("recall", self.recall_session_pending(key)),
                ]
                .into_iter()
                .filter_map(|(name, held)| held.then_some(name))
                .collect();
                self.diagnostic(
                    "info",
                    "game.session_terminated",
                    &format!(
                        "session {} generation {}: {reason:?}; logout pending: {pending:?}; staff phase: {:?}; staff failure: {:?}",
                        key.id,
                        key.generation,
                        self.staff_pending_phase(key),
                        self.staff_failure(),
                    ),
                );
                if let Some(session) = self.sessions.get_mut(&key) {
                    session.terminated = true;
                    session.disconnected = true;
                    if let Some(dat) = self.dat.as_mut() {
                        dat.forget(key);
                    }
                    Ok(())
                } else if self.network_output.len() < self.limits.messages {
                    if self.auth_inflight.contains(&key) {
                        self.auth_cancelled.insert(key);
                    }
                    self.network_output
                        .push_back(NetworkCommand::DrainCompleted { key });
                    Ok(())
                } else {
                    Err(NetworkEvent::Terminated { key, reason })
                }
            }
            NetworkEvent::CommandRejected { key } => {
                if let Some(session) = self.sessions.get_mut(&key)
                    && !session.disconnected
                    && !session.closing
                {
                    session.failure = Some("network rejected trusted lifecycle command".into());
                }
                Ok(())
            }
        }
    }
    pub(super) fn flush_output(&mut self) {
        for _ in 0..self.limits.work_per_poll {
            let Some(command) = self.network_output.pop_front() else {
                break;
            };
            if let Err(TrySendError::Full(command) | TrySendError::Disconnected(command)) =
                self.network.try_send(command)
            {
                self.network_output.push_front(command);
                break;
            }
        }
    }
}

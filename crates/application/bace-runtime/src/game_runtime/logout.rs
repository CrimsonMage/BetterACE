//! Atomic detach freezes the last live state before final writes. No network
//! logout success or lease release occurs until every owned row is durable.
use super::*;
use bace_persistence::{CharacterLease, OwnershipState, SaveSnapshot};
use bace_simulation::{Command, PlayerDetachRequest};

#[cfg(test)]
mod tests;

pub(super) struct Work {
    pub adopted: bool,
    request: Option<u64>,
    detached: Option<bace_simulation::DetachedPlayer>,
    staged: bool,
    frozen: Option<SaveSnapshot>,
    lease: CharacterLease,
    database_pending: bool,
    offline: Option<CharacterLease>,
    roster: Option<Vec<u8>>,
    #[cfg(test)]
    detach_retries: u64,
    detach_blocker: Option<&'static str>,
    detach_blocked_since: Option<Duration>,
}
pub(super) struct Completion {
    key: SessionKey,
    result: Result<CharacterLease, String>,
}
impl GameRuntime {
    pub(super) fn accept_logout_io(&mut self, done: Completion) -> Result<(), String> {
        let work = self
            .logout
            .get_mut(&done.key)
            .ok_or("logout completion owner missing")?;
        work.database_pending = false;
        match done.result {
            Ok(lease) => work.offline = Some(lease),
            Err(error) => {
                self.sessions
                    .get_mut(&done.key)
                    .ok_or("logout session missing")?
                    .failure = Some(error)
            }
        }
        Ok(())
    }

    pub(super) fn poll_logout(&mut self, elapsed: Duration, unix: u64) -> Result<(), String> {
        if let Some(done) = ready(&mut self.logout_job) {
            self.accept_logout_io(done)?;
        }
        if self.unexpected_detach.is_some() {
            return Err("unrelated detached owner retained".into());
        }
        let mut retry_next_poll = BTreeSet::new();
        for _ in 0..self.limits.work_per_poll {
            if self.visibility.retirements.len() >= 65536 {
                break;
            }
            let Ok(outcome) = self.simulation.player_detach_outcomes().try_recv() else {
                break;
            };
            let key = self
                .logout
                .iter()
                .find(|(_, w)| w.request == Some(outcome.correlation))
                .map(|(k, _)| *k);
            let Some(key) = key else {
                self.unexpected_detach = Some(Box::new(outcome));
                return Err("unrelated detached owner retained".into());
            };
            if self.players.binding_for(key) != Some(outcome.binding) {
                self.unexpected_detach = Some(Box::new(outcome));
                return Err("detached binding mismatch".into());
            }
            if let Err(error) = self.finish_portal_disconnect(
                key,
                outcome.correlation,
                outcome.binding,
                outcome.result.is_ok(),
            ) {
                self.unexpected_detach = Some(Box::new(outcome));
                return Err(error);
            }
            let work = self.logout.get_mut(&key).expect("matched logout");
            work.request = None;
            if outcome.result.is_err() {
                self.online_saves
                    .set_detach_pending(outcome.binding.actor.0, false)?;
            }
            match outcome.result {
                Ok(detached) => {
                    let actor = detached.actor.id;
                    let tick = detached.snapshot.tick();
                    work.detached = Some(detached);
                    self.players.stop_world_replication(key, outcome.binding)?;
                    self.visibility.retirements.insert(actor, tick);
                }
                Err(bace_simulation::CharacterRegistrationError::DurabilityPending) => {
                    // Give the operation that blocked detach an adapter turn
                    // to reserve persistence before reinstating detach_pending.
                    retry_next_poll.insert(key);
                    #[cfg(test)]
                    {
                        work.detach_retries = work.detach_retries.saturating_add(1);
                    }
                    if work.detach_blocker != outcome.pending_reason {
                        work.detach_blocker = outcome.pending_reason;
                        work.detach_blocked_since = Some(elapsed);
                    }
                    if work.detach_blocked_since.is_some_and(|start| {
                        elapsed.saturating_sub(start) >= Duration::from_secs(5)
                    }) {
                        work.detach_blocked_since = None;
                        let reason = work
                            .detach_blocker
                            .unwrap_or("unspecified simulation owner");
                        self.diagnostic(
                            "warn",
                            "game.logout_waiting_for_detach",
                            &format!(
                                "session {} generation {} character {:#010x} retained by {reason}",
                                key.id, key.generation, outcome.binding.actor.0,
                            ),
                        );
                    }
                }
                Err(error) => {
                    self.sessions
                        .get_mut(&key)
                        .expect("retained session")
                        .failure = Some(format!("detach rejected: {error:?}"))
                }
            }
        }
        let keys: Vec<_> = self
            .sessions
            .iter()
            // A session failure is diagnostic state, not permission to retain
            // its world actor and Online lease after the peer disconnects.
            .filter(|(key, s)| s.terminated || self.draining || self.logoff_requested.contains(key))
            .filter(|(key, _)| !retry_next_poll.contains(key))
            .take(self.limits.work_per_poll)
            .map(|(k, _)| *k)
            .collect();
        for key in keys {
            if let Err(error) = self.advance_logout(key, elapsed, unix) {
                self.sessions
                    .get_mut(&key)
                    .expect("retained logout session")
                    .failure = Some(error);
            }
        }
        Ok(())
    }
    fn advance_logout(
        &mut self,
        key: SessionKey,
        elapsed: Duration,
        unix: u64,
    ) -> Result<(), String> {
        self.cancel_staff_unsubmitted_for_logout(key);
        if (self.social_ingress_blocked(key) || self.staff_ingress_blocked(key))
            || self.progression_ingress_blocked(key)
            || self.inventory_ingress_blocked(key)
            || self.healing_kit_ingress_blocked(key)
            || self.vendor_ingress_blocked(key)
            || self.housing.blocks(key)
            || self.crafting_ingress_blocked(key)
            || self.skill_device_ingress_blocked(key)
            || self.attribute_transfer_ingress_blocked(key)
            || self.pet_ingress_blocked(key)
            || self.creation_ingress_blocked(key)
            || self.magic_ingress_blocked(key)
            || self.combat_ingress_blocked(key)
            || self.npc_session_pending(key)
            || self.movement_pending(key)
            || self.portal_session_pending(key)
            || self.death_session_pending(key)
            || self.recall_session_pending(key)
        {
            return Ok(());
        }
        let session = self.sessions.get(&key).ok_or("logout session missing")?;
        if session.loading.as_ref().is_none_or(|loading| {
            loading.phase == lifecycle::Phase::Admission && loading.online.is_none()
        }) && let Some(lease) = self.players.loading_lease_for_abort(key)
        {
            if !self.login_busy_for(key) && !self.login_queue.iter().any(|(owner, _)| *owner == key)
            {
                self.login_queue
                    .push_back((key, PlayerIoAction::Abort(lease)));
            }
            return Ok(());
        }
        let Some(loading) = &session.loading else {
            if !session.disconnected {
                if !session.closing && self.network_output.len() < self.limits.messages {
                    self.network_output
                        .push_back(NetworkCommand::Terminate { key });
                    self.sessions
                        .get_mut(&key)
                        .expect("retained session")
                        .closing = true;
                }
                return Ok(());
            }
            // A failed decode may own a lease even when the runtime never
            // received its LoadedPlayer. The lifecycle owner reveals it on return.
            if session.failure.is_some() && self.players.io_busy() {
                return Ok(());
            }
            if !self.login_busy_for(key)
                && !self.login_queue.iter().any(|(k, _)| *k == key)
                && self.network_output.len() < self.limits.messages
            {
                self.network_output
                    .push_back(NetworkCommand::DrainCompleted { key });
                self.login_queue.push_back((key, PlayerIoAction::Retire));
            }
            return Ok(());
        };
        // Cold/admission ownership may be in flight; finish its exact transition
        // rather than racing an abort against an accepted body.
        let Some(lease) = loading.online else {
            return Ok(());
        };
        // EntryFailed has a completed snapshot and never submitted entry.
        // Otherwise wait for the exact entered receipt before detaching.
        if !matches!(
            loading.phase,
            lifecycle::Phase::Entered | lifecycle::Phase::EntryFailed
        ) {
            return Ok(());
        }
        let binding = loading.loaded.binding;
        let actor = binding.actor.0;
        if !self.logout.contains_key(&key) {
            self.online_saves.drain_player(actor, elapsed)?;
            self.logout.insert(
                key,
                Work {
                    adopted: false,
                    request: None,
                    detached: None,
                    staged: false,
                    frozen: None,
                    lease,
                    database_pending: false,
                    offline: None,
                    roster: None,
                    #[cfg(test)]
                    detach_retries: 0,
                    detach_blocker: None,
                    detach_blocked_since: Some(elapsed),
                },
            );
        }
        let work = &self.logout[&key];
        if work.adopted {
            let roster_pending =
                self.login_busy_for(key) || self.login_queue.iter().any(|(k, _)| *k == key);
            if (self.draining || session.terminated || session.closing) && !session.disconnected {
                if !session.closing && self.network_output.len() < self.limits.messages {
                    self.network_output
                        .push_back(NetworkCommand::Terminate { key });
                    self.sessions
                        .get_mut(&key)
                        .expect("retained session")
                        .closing = true;
                }
                return Ok(());
            }
            if session.disconnected || self.draining {
                if !roster_pending && self.network_output.len() < self.limits.messages {
                    self.logout_completed(key)?;
                }
            } else if work.roster.is_some() && self.network_output.len() + 2 <= self.limits.messages
            {
                self.logout_completed(key)?;
            } else if work.roster.is_none() && session.failure.is_none() && !roster_pending {
                self.login_queue
                    .push_back((key, PlayerIoAction::RosterAfterLogout));
            }
            return Ok(());
        }
        if work.detached.is_none() {
            if work.request.is_some() || !self.online_saves.detach_ready(actor)? {
                return Ok(());
            }
            if !self.queue_corpse_viewer_detach(key)? {
                return Ok(());
            }
            let (saved, _, _) = self
                .online_saves
                .baseline(actor)
                .ok_or("logout baseline missing")?;
            let expected_revision = saved.player.entity.mutation_revision;
            let expected_items = self
                .online_saves
                .inventory_baselines(actor)
                .iter()
                .map(|i| {
                    (
                        bace_types::EntityId(i.entity.object_id),
                        i.entity.mutation_revision,
                    )
                })
                .collect();
            let token = self.token()?;
            if self
                .simulation
                .input()
                .try_submit(Command::DetachPlayer(PlayerDetachRequest {
                    correlation: token,
                    binding,
                    expected_revision,
                    expected_items,
                    capture_final: true,
                }))
                .is_ok()
            {
                self.logout.get_mut(&key).expect("logout").request = Some(token);
                self.online_saves.set_detach_pending(actor, true)?;
                self.begin_portal_disconnect(key, token)?;
            }
            return Ok(());
        }
        if !work.staged {
            let snapshot = work
                .detached
                .as_ref()
                .expect("detached owner")
                .snapshot
                .clone();
            self.online_saves
                .stage_detached_snapshot(snapshot, elapsed, unix)?;
            self.logout.get_mut(&key).expect("logout").staged = true;
        }
        // The next durability turn dispatches this checkpoint with other
        // due owners, even if the five-second interval hasn't elapsed.
        if !self.online_saves.player_clean(actor) {
            return Ok(());
        }
        let work = self.logout.get_mut(&key).expect("logout");
        if let Some(offline) = work.offline {
            if !self.login_busy_for(key) && !self.login_queue.iter().any(|(k, _)| *k == key) {
                self.login_queue
                    .push_back((key, PlayerIoAction::Logout(offline)));
            }
            return Ok(());
        }
        if work.database_pending || self.logout_job.is_some() {
            return Ok(());
        }
        if work.frozen.is_none() {
            let (saved, version, _) = self
                .online_saves
                .baseline(actor)
                .ok_or("final logout baseline missing")?;
            work.frozen = Some(SaveSnapshot {
                object_id: actor,
                mutation_revision: saved.player.entity.mutation_revision,
                expected_version: version,
                bytes: saved.encode().map_err(|e| e.to_string())?,
            });
        }
        let snapshot = work
            .frozen
            .as_ref()
            .expect("retained final payload")
            .clone();
        let lease = work.lease;
        work.database_pending = true;
        let store = self.bootstrap.store.clone();
        self.logout_job = Some(Box::pin(async move {
            Completion {
                key,
                result: finish(&store, lease, &snapshot).await,
            }
        }));
        Ok(())
    }
    pub(super) fn accept_logoff_roster(
        &mut self,
        key: SessionKey,
        roster: Vec<u8>,
    ) -> Result<(), String> {
        let work = self
            .logout
            .get_mut(&key)
            .filter(|work| work.adopted && work.offline.is_some() && work.roster.is_none())
            .ok_or("logout roster completion without its offline owner")?;
        work.roster = Some(roster);
        Ok(())
    }
    fn logout_completed(&mut self, key: SessionKey) -> Result<(), String> {
        let work = self
            .logout
            .get(&key)
            .ok_or("offline logout owner missing")?;
        let actor = work.lease.character_id;
        if work.offline.is_none() || !work.staged || work.detached.is_none() {
            return Err("logout receipt before final ownership drain".into());
        }
        let retire = self.sessions[&key].disconnected || self.draining;
        let required = if retire { 1 } else { 2 };
        if self.network_output.len() + required > self.limits.messages {
            return Err("logout output backpressure".into());
        }
        let server_name = if retire {
            None
        } else {
            if work.roster.is_none() || !self.logoff_requested.contains(&key) {
                return Err("character logoff completion without its roster request".into());
            }
            Some(self.roster_server_name()?)
        };
        self.online_saves.forget_clean(actor)?;
        let work = self.logout.remove(&key).expect("validated offline owner");
        self.logoff_requested.remove(&key);
        self.diagnostic(
            "info",
            "game.logout_completed",
            &format!(
                "session {} generation {}: character {actor:#010x} saved and Offline",
                key.id, key.generation
            ),
        );
        let session = self.sessions.get_mut(&key).expect("retained session");
        session.loading = None;
        if retire {
            self.network_output
                .push_back(NetworkCommand::DrainCompleted { key });
            self.login_queue.push_back((key, PlayerIoAction::Retire));
        } else {
            // Both commands use the same adapter FIFO. The peer accepts character
            // selection before it can send the refreshed roster to the client.
            self.network_output
                .push_back(NetworkCommand::LogoutCommitted { key });
            self.network_output
                .push_back(NetworkCommand::SendOrderedBatch {
                    key,
                    messages: vec![
                        (
                            9,
                            bace_wire::CharacterReply::LoggedOff
                                .encode()
                                .expect("constant logout response"),
                        ),
                        (9, work.roster.expect("validated logout roster")),
                        (9, server_name.expect("validated server name")),
                    ],
                });
        }
        Ok(())
    }
    pub fn retry_player(&mut self, key: SessionKey) -> Result<(), String> {
        if !self.sessions.contains_key(&key) {
            return Err("unknown retry session".into());
        }
        let progression = self.retry_progression(key);
        let inventory = self.retry_inventory(key);
        let healing = self.retry_healing_kit(key);
        let mana_stone = self.retry_mana_stone(key);
        let crafting = self.retry_crafting(key);
        let recall = self.retry_recall(key);
        let staff = self.retry_staff_session(key);
        let portal = self.retry_portal_session(key);
        let death = self.retry_death_session(key);
        let skill_device = self.retry_skill_device(key);
        let attribute_transfer = self.retry_attribute_transfer_session(key);
        let pet = self.retry_pet_session(key);
        let subsystem = progression
            || inventory
            || healing
            || mana_stone
            || crafting
            || portal
            || death
            || skill_device
            || attribute_transfer
            || pet
            || recall;
        let session = self.sessions.get_mut(&key).expect("checked session");
        if session.failure.take().is_none() && !subsystem && !staff {
            return Err("player has no failed work".into());
        }
        Ok(())
    }
}

#[cfg(test)]
impl GameRuntime {
    pub(in crate::game_runtime) fn logout_probe(&self, key: SessionKey) -> String {
        let Some(work) = self.logout.get(&key) else {
            return format!(
                "logout pending before detach (requested={}, NPC={}, portal={}, movement={}, combat={}, corpse_access={}, death={})",
                self.logoff_requested.contains(&key),
                self.npc_session_pending(key),
                self.portal_session_pending(key),
                self.movement_pending(key),
                self.combat_ingress_blocked(key),
                self.corpse_access_ingress_blocked(key),
                self.death_session_pending(key),
            );
        };
        format!(
            "logout detach request={} retries={} blocker={:?} captured={} staged={} clean={} offline={} adopted={}; session failure={:?}",
            work.request.is_some(),
            work.detach_retries,
            work.detach_blocker,
            work.detached.is_some(),
            work.staged,
            self.online_saves.player_clean(work.lease.character_id),
            work.offline.is_some(),
            work.adopted,
            self.player_failure(key),
        )
    }
}
pub(crate) async fn finish(
    store: &bace_db_sqlite::SqliteStore,
    online: CharacterLease,
    snapshot: &SaveSnapshot,
) -> Result<CharacterLease, String> {
    let logging = CharacterLease {
        epoch: online
            .epoch
            .checked_add(1)
            .ok_or("logout epoch exhausted")?,
        state: OwnershipState::LoggingOut,
        ..online
    };
    let offline = CharacterLease {
        state: OwnershipState::Offline,
        ..logging
    };
    // Each transition itself serializes on the row lock. On an uncertain result,
    // retain exact bytes and call this bounded resolver again; never new payloads.
    match store
        .character_lease(online.character_id)
        .await
        .map_err(|e| e.to_string())?
    {
        Some(actual) if actual == online => {
            store
                .begin_logout(online)
                .await
                .map_err(|e| e.to_string())?;
        }
        Some(actual) if actual == logging => {}
        Some(actual) if actual == offline => {
            let stored = store
                .load(snapshot.object_id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("offline logout snapshot missing")?;
            if stored.persisted_version
                != snapshot
                    .expected_version
                    .checked_add(1)
                    .ok_or("logout snapshot version exhausted")?
                || stored.bytes != snapshot.bytes
            {
                return Err("offline logout payload mismatch".into());
            }
            return Ok(offline);
        }
        _ => return Err("logout ownership fence changed".into()),
    }
    let (receipt, ack) = store
        .finish_logout(logging, snapshot)
        .await
        .map_err(|e| e.to_string())?;
    if receipt != offline
        || ack.object_id != snapshot.object_id
        || ack.mutation_revision != snapshot.mutation_revision
        || ack.persisted_version != snapshot.expected_version + 1
    {
        return Err("logout durable acknowledgment mismatch".into());
    }
    Ok(receipt)
}

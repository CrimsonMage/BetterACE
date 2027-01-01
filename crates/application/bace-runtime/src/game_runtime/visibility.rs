//! Complete cold blueprints and accepted owner views meet only in replication.
//! The client knowledge set advances on exact reliable admission receipts.
use super::*;
use crate::{
    visibility_assets::PreparedVisibilityObject,
    visibility_service::{VisibilityLimits, VisibilityService},
};
use std::collections::BTreeSet;

fn is_visibility_receipt(correlation: u64) -> bool {
    correlation & 0xff00_0000_0000_0000 == 0x5600_0000_0000_0000
}

fn network_recipient(command: &NetworkCommand) -> SessionKey {
    match command {
        NetworkCommand::Authenticated { key, .. }
        | NetworkCommand::RejectBanned { key, .. }
        | NetworkCommand::Send { key, .. }
        | NetworkCommand::SendBatch { key, .. }
        | NetworkCommand::SendOrderedBatch { key, .. }
        | NetworkCommand::SendReliableBatch { key, .. }
        | NetworkCommand::EnterWorldCommitted { key }
        | NetworkCommand::LogoutCommitted { key }
        | NetworkCommand::TerminateAfterFlush { key, .. }
        | NetworkCommand::Terminate { key }
        | NetworkCommand::DrainCompleted { key } => *key,
    }
}

pub(super) struct VisibilityRuntime {
    pub service: VisibilityService,
    pending_source: Option<(u64, PreparedVisibilityObject)>,
    pub retirements: BTreeMap<bace_types::EntityId, u64>,
}
impl VisibilityRuntime {
    pub(super) fn new(limits: GameRuntimeLimits) -> Result<Self, String> {
        let batch_bytes = limits.message_bytes.min(1024 * 1024);
        let codec = bace_wire::ObjectCodecLimits {
            max_message_bytes: batch_bytes,
            max_model_entries: 255,
            max_children: 128,
            max_restrictions: 1024,
            max_motion_commands: 32,
            max_string_bytes: 4096,
        };
        let service = VisibilityService::new(VisibilityLimits {
            observers: limits.sessions,
            objects: 65536,
            known_per_observer: 4096,
            batch_bytes,
            retained_bytes: 64 * 1024 * 1024,
            codec,
        })
        .map_err(|error| format!("visibility startup: {error:?}"))?;
        Ok(Self {
            service,
            pending_source: None,
            retirements: BTreeMap::new(),
        })
    }
    pub(super) fn has_pending(&self) -> bool {
        self.pending_source.is_some() || !self.retirements.is_empty() || self.service.pending()
    }
}
impl GameRuntime {
    pub(super) fn claim_projectiles(
        &mut self,
        count: u16,
    ) -> Job<Result<Vec<bace_db_sqlite::ProjectileLease>, String>> {
        if !self.visibility.service.projectile_refill_room(count) {
            return Box::pin(async { Err("projectile lease capacity".into()) });
        }
        let store = self.bootstrap.store.clone();
        let epoch = self.bootstrap.world_owner.epoch();
        let now = self.last_elapsed;
        // A terminal event can pass blocked ingress. Account for that suffix
        // and for adapter-owned batches even after the session owner exits.
        let held = self
            .sessions
            .keys()
            .copied()
            .chain(self.input.iter().filter_map(|event| match event {
                NetworkEvent::Message { key, .. }
                | NetworkEvent::ReliableBatchAdmission { key, .. } => Some(*key),
                _ => None,
            }))
            .chain(self.network_output.iter().map(network_recipient))
            .chain(self.reliable_admissions.iter().map(|(key, _, _)| *key));
        let retired = self.visibility.service.reusable_projectiles(
            now,
            usize::from(count),
            held.map(|key| key.generation),
        );
        Box::pin(async move {
            store
                .claim_projectile_aliases(epoch, now, count, retired)
                .await
                .map_err(|e| e.to_string())
        })
    }

    pub(super) fn visibility_relocation_pending(&self) -> bool {
        self.portals.publication_pending()
            || self.portals.output_pending()
            || self.recalls.output_pending()
            || self
                .rewards
                .observers
                .iter()
                .any(|work| work.reset_visibility)
    }

    pub(super) fn defer_visibility_batch(&mut self, key: SessionKey, correlation: u64) -> bool {
        if !is_visibility_receipt(correlation) {
            return false;
        }
        if self
            .sessions
            .get(&key)
            .is_none_or(|s| s.terminated || s.closing || s.disconnected)
        {
            self.visibility.service.unbind(key);
            self.visibility
                .service
                .take_retired_admission(key, correlation);
        } else if !self
            .visibility
            .service
            .defer_reliable_admission(key, correlation)
        {
            self.diagnostic(
                "warn",
                "game.visibility_admission",
                &format!("unmatched visibility pressure for {key:?}, receipt {correlation}"),
            );
            if let Some(session) = self.sessions.get_mut(&key) {
                session.terminated = true;
            }
        }
        true
    }

    /// The top-level client packet contains only the requested object GUID.
    /// Return false when the ordered network lane needs the request retained.
    pub(super) fn handle_object_description_request(
        &mut self,
        key: SessionKey,
        bytes: &[u8],
    ) -> Result<bool, String> {
        let [_, _, _, _, a, b, c, d] = bytes else {
            return Ok(true);
        };
        let Some(binding) = self.players.binding_for(key) else {
            return Ok(true);
        };
        if !self.players.entered(binding.actor) {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }
        let id = bace_types::EntityId(u32::from_le_bytes([*a, *b, *c, *d]));
        if let Some(bytes) = self
            .visibility
            .service
            .project_requested_appearance(key, id, &mut self.players)
            .map_err(|error| format!("requested object description {:#010x}: {error:?}", id.0))?
        {
            self.network_output.push_back(NetworkCommand::Send {
                key,
                queue: 10,
                bytes,
            });
        }
        Ok(true)
    }

    pub(super) fn register_player_visibility(
        &mut self,
        key: SessionKey,
        revision: u64,
        tick: u64,
        entry: &crate::player_entry::PreparedPlayerEntry,
    ) -> Result<(), String> {
        let mut children = Vec::with_capacity(entry.self_object.physics.options.children.len());
        for child in &entry.self_object.physics.options.children {
            let object = entry
                .possessions
                .iter()
                .find_map(|p| match p {
                    crate::player_entry::PreparedEntryPossession::Create(object)
                        if object.object_id == child.object_id =>
                    {
                        Some(object)
                    }
                    _ => None,
                })
                .ok_or("public player attachment source missing")?;
            children.push(Arc::new((**object).clone()));
        }
        self.visibility
            .service
            .register_object(
                key.generation,
                revision
                    .checked_add(1)
                    .ok_or("player blueprint revision overflow")?,
                tick,
                Arc::new(entry.self_object.clone()),
                children,
            )
            .map_err(|error| format!("player visibility blueprint: {error:?}"))
    }
    pub(super) fn poll_visibility(&mut self) -> Result<(), String> {
        if let Some(update) = self.pending_inventory_equipment_visibility().cloned() {
            self.visibility
                .service
                .replace_equipment_blueprint(&update)
                .map_err(|error| format!("equipment visibility handoff retained: {error:?}"))?;
            self.acknowledge_inventory_equipment_visibility(update.operation)?;
        }

        for _ in 0..self.limits.work_per_poll {
            let Some((&actor, &tick)) = self.visibility.retirements.first_key_value() else {
                break;
            };
            self.visibility
                .service
                .retire_object(actor, tick)
                .map_err(|error| format!("visibility retirement retained: {error:?}"))?;
            self.visibility.retirements.remove(&actor);
        }
        for _ in 0..self.limits.work_per_poll {
            let Some(retirement) = self
                .world
                .as_ref()
                .and_then(|world| world.regions.visibility_retirement())
            else {
                break;
            };
            self.visibility
                .service
                .retire_object(retirement.0, retirement.1)
                .map_err(|error| format!("region visibility retirement retained: {error:?}"))?;
            self.world
                .as_mut()
                .expect("retained region owner")
                .regions
                .acknowledge_visibility_retirement(retirement)?;
        }
        for _ in 0..self.limits.work_per_poll {
            if self.visibility.pending_source.is_none() {
                self.visibility.pending_source = self
                    .world
                    .as_mut()
                    .and_then(|world| world.regions.take_visibility_source());
            }
            let Some((tick, source)) = &mut self.visibility.pending_source else {
                break;
            };
            let id = bace_types::EntityId(source.description.object_id);
            let hidden_hook = source.description.game.description_flags & 0x80 != 0
                && self
                    .world
                    .as_ref()
                    .and_then(|world| world.regions.world_item_source(id))
                    .is_some_and(|s| s.item.entity.state.weenie_type == 56);
            if hidden_hook {
                source.set_hook_visible(true);
            }
            if let Err(error) = source.register(&mut self.visibility.service, *tick) {
                if hidden_hook {
                    source.set_hook_visible(false);
                }
                return Err(format!("region visibility blueprint retained: {error:?}"));
            }
            if hidden_hook {
                self.visibility.service.set_hook_visible(id, false);
            }
            self.visibility.pending_source = None;
        }
        for _ in 0..self.limits.work_per_poll {
            let Some(index) = self
                .reliable_admissions
                .iter()
                .position(|(_, id, _)| is_visibility_receipt(*id))
            else {
                break;
            };
            let (key, correlation, accepted) = self.reliable_admissions[index];
            // A disconnected peer can reject a batch already submitted to the
            // network thread. Its client knowledge is gone, so release that
            // observer instead of retaining a global lifecycle failure.
            if self
                .sessions
                .get(&key)
                .is_none_or(|session| session.disconnected)
            {
                self.visibility.service.unbind(key);
                self.visibility
                    .service
                    .take_retired_admission(key, correlation);
                self.reliable_admissions.remove(index);
                continue;
            }
            match self
                .visibility
                .service
                .reliable_admission(key, correlation, accepted)
            {
                Ok(true) => {
                    self.reliable_admissions.remove(index);
                }
                Ok(false)
                    if self
                        .sessions
                        .get(&key)
                        .is_none_or(|session| session.terminated || session.closing) =>
                {
                    self.reliable_admissions.remove(index);
                }
                Ok(false) => {
                    if let Some(session) = self.sessions.get_mut(&key) {
                        session.terminated = true;
                    }
                    self.reliable_admissions.remove(index);
                    self.diagnostic(
                        "warn",
                        "game.visibility_admission",
                        &format!("unmatched visibility receipt for {key:?}: {correlation}"),
                    );
                }
                Err(error) => {
                    // Failed admission closes that generation; its prior client
                    // knowledge remains owned until the lifecycle unbinds it.
                    if let Some(session) = self.sessions.get_mut(&key) {
                        session.terminated = true;
                    }
                    self.reliable_admissions.remove(index);
                    self.diagnostic(
                        "warn",
                        "game.visibility_admission",
                        &format!("rejected visibility admission for {key:?}: {error:?}"),
                    );
                }
            }
        }
        // Relocation may invalidate an entire view. It keeps the global fence.
        if self.visibility_relocation_pending() {
            return self
                .visibility
                .service
                .poll_pending(&self.simulation, &mut self.players, &self.network)
                .map_err(|error| format!("fenced visibility output retained: {error:?}"));
        }
        // Ordered actor events protect existing and potential audience members.
        // Queued private network commands already name their exact generation.
        let protected_actors = self
            .rewards
            .observers
            .iter()
            .map(|work| work.actor)
            .collect();
        let mut fenced_recipients: BTreeSet<_> =
            self.network_output.iter().map(network_recipient).collect();
        self.observer_output
            .fence_unfinished_recipients(&mut fenced_recipients);
        self.visibility
            .service
            .fence_gameplay_recipients(&protected_actors, &mut fenced_recipients);
        let result = self
            .visibility
            .service
            .poll_ordered_gameplay(
                &self.simulation,
                &mut self.players,
                &self.network,
                &fenced_recipients,
                &protected_actors,
            )
            .map_err(|error| format!("visibility output retained: {error:?}"));
        for (key, _) in self.visibility.service.failed_sessions() {
            if let Some(session) = self.sessions.get_mut(&key) {
                session.terminated = true;
            }
        }
        result
    }
}

impl GameRuntime {
    pub(super) fn apply_hook_visibility(
        &mut self,
        house: bace_types::EntityId,
        visible: bool,
    ) -> Result<(), String> {
        let Some(world) = &mut self.world else {
            return Ok(());
        };
        for hook in world.regions.dwelling_hooks(house) {
            let occupied = !world.regions.container_children(hook)?.is_empty();
            let show = visible || occupied;
            self.visibility.service.set_hook_visible(hook, show);
            world.regions.set_queued_hook_visibility(hook, show);
            if let Some((_, view)) = &mut self.visibility.pending_source
                && view.description.object_id == hook.0
            {
                view.set_hook_visible(show);
            }
        }
        Ok(())
    }
}

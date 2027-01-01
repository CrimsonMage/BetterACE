use super::*;
use std::ops::Bound::{Excluded, Unbounded};

const OBSERVER_PHASES_PER_POLL: usize = 64;
// Even when sessions are numerous, keep at most one tick of visibility
// requests in flight. Acknowledgements and fresh reads share the phase budget.
const MAX_PENDING_READS_PER_KIND: usize = bace_simulation::VIEW_OUTCOME_BATCH;

impl Observer {
    /// Retirements fence pre-removal reads even for distant observers. Once
    /// those reads and their reliable publications drain, only actual client
    /// knowledge or a dropper/picker handoff can require a delete or forget.
    pub(super) fn retirement_ready(&mut self) -> bool {
        if self.query.is_some()
            || self.view_request.is_some()
            || self.view_query.is_some()
            || self.publication.is_some()
            || self.knowledge.pending().is_some()
        {
            return false;
        }
        // Bound the cost of a logout wave per observer visit. Never search
        // past a live FIFO barrier, including a pending projectile delete.
        for _ in 0..16 {
            let Some(front) = self.retirements.front() else {
                return false;
            };
            if front.keep_in_bag
                || front.dropped_instance.is_some()
                || self.sent.contains_key(&front.entity)
                || self.knowledge.knows(front.entity)
            {
                return true;
            }
            self.retirements.pop_front();
        }
        false
    }
}

struct ObserverReadSlots {
    visibility: usize,
    object_view: usize,
}

impl VisibilityService {
    pub fn accept_visibility(
        &mut self,
        outcome: VisibilityOutcome,
    ) -> Result<(), VisibilityServiceError> {
        let Some((&key, _)) = self
            .observers
            .iter()
            .find(|(_, o)| o.query == Some(outcome.correlation))
        else {
            return Ok(());
        };
        let o = self.observers.get_mut(&key).expect("found");
        o.query = None;
        let mut snapshot = match outcome.result {
            Ok(s) => s,
            Err((_, buffer)) => {
                o.buffer = buffer;
                return Ok(());
            }
        };
        // A missing cold model is never replaced with a placeholder or recorded
        // as client knowledge. Hidden source objects use the normal PVS grace.
        snapshot.candidates.retain(|c| {
            self.objects.get(&c.entity).is_some_and(|object| {
                object.blueprint.admitted_tick <= snapshot.tick
                    && object
                        .hook_visible
                        .unwrap_or(object.blueprint.description.game.description_flags & 0x80 == 0)
            })
        });
        let ids: Vec<_> = snapshot.candidates.iter().map(|c| c.entity).collect();
        if let Err((error, snapshot)) = o.knowledge.stage(snapshot) {
            o.buffer = snapshot.candidates;
            // A gameplay publication can advance the observer watermark while
            // an older simulation read is in flight. That read owns no client
            // knowledge or reliable output. Reuse its buffer and query again.
            if error == bace_replication::SpatialVisibilityError::StaleSnapshot {
                return Ok(());
            }
            return Err(VisibilityServiceError::ProjectionDetail {
                object: o.binding.actor.0,
                reason: format!("visibility knowledge stage: {error:?}"),
            });
        }
        for id in &ids {
            if o.sent
                .get(id)
                .zip(self.objects.get(id))
                .is_some_and(|(sent, current)| {
                    sent.blueprint.incarnation != current.blueprint.incarnation
                })
            {
                o.knowledge.recreate_pending(*id).map_err(|error| {
                    VisibilityServiceError::ProjectionDetail {
                        object: id.0,
                        reason: format!("visibility recreate pending: {error:?}"),
                    }
                })?;
            }
        }
        let delta = o.knowledge.pending().expect("staged");
        let mut entities: Vec<_> = ids
            .into_iter()
            .filter(|id| o.knowledge.knows(*id) || delta.creates.binary_search(id).is_ok())
            .collect();
        if self.objects.contains_key(&o.binding.actor) {
            entities.push(o.binding.actor);
            entities.sort_unstable();
        }
        if entities.len() > 4097 {
            return Err(VisibilityServiceError::Capacity);
        }
        let correlation = self.next()?;
        let o = self.observers.get_mut(&key).expect("found");
        o.view_request = Some(ObjectViewRequest {
            correlation,
            binding: o.binding,
            entities,
        });
        Ok(())
    }
    pub fn reliable_admission(
        &mut self,
        key: SessionKey,
        correlation: u64,
        accepted: bool,
    ) -> Result<bool, VisibilityServiceError> {
        if self.take_retired_admission(key, correlation) {
            return Ok(true);
        }
        let Some(o) = self.observers.get_mut(&key) else {
            return Ok(false);
        };
        let Some(p) = o
            .publication
            .as_mut()
            .filter(|p| p.inflight == Some(correlation))
        else {
            return Ok(false);
        };
        p.inflight = None;
        if !accepted {
            o.failed = Some(VisibilityServiceError::Rejected);
            return Err(VisibilityServiceError::Rejected);
        }
        p.messages.pop_front();
        if p.messages.is_empty() {
            let p = o.publication.take().expect("present");
            self.retained_bytes -= p.bytes;
            if let Some(snapshot) = o.knowledge.commit(p.ticket).map_err(|error| {
                VisibilityServiceError::ProjectionDetail {
                    object: o.binding.actor.0,
                    reason: format!("reliable knowledge commit: {error:?}"),
                }
            })? {
                o.buffer = snapshot.candidates;
            }
            for id in p.removes {
                o.sent.remove(&id);
            }
            o.sent.extend(p.sent);
            if let Some(sent) = p.self_sent {
                o.self_sent = Some(sent);
            }
        }
        Ok(true)
    }
    pub(crate) fn defer_reliable_admission(&mut self, key: SessionKey, correlation: u64) -> bool {
        if self.take_retired_admission(key, correlation) {
            return true;
        }
        let Some(publication) = self
            .observers
            .get_mut(&key)
            .and_then(|observer| observer.publication.as_mut())
            .filter(|publication| publication.inflight == Some(correlation))
        else {
            return false;
        };
        publication.inflight = None;
        true
    }
    pub fn drive(
        &mut self,
        input: &SimulationInput,
        network: &NetworkThread,
        fenced_recipients: &BTreeSet<SessionKey>,
    ) -> Result<(), VisibilityServiceError> {
        self.drive_mode(input, network, false, fenced_recipients)
    }
    pub(super) fn drive_pending(
        &mut self,
        input: &SimulationInput,
        network: &NetworkThread,
    ) -> Result<(), VisibilityServiceError> {
        self.drive_mode(input, network, true, &BTreeSet::new())
    }
    fn drive_mode(
        &mut self,
        input: &SimulationInput,
        network: &NetworkThread,
        pending_only: bool,
        fenced_recipients: &BTreeSet<SessionKey>,
    ) -> Result<(), VisibilityServiceError> {
        let mut pending_visibility = 0;
        let mut pending_views = 0;
        for observer in self.observers.values() {
            pending_visibility += usize::from(observer.query.is_some());
            pending_views += usize::from(observer.view_query.is_some());
        }
        // Keep the shared simulation FIFO from accumulating multiple ticks of
        // read work ahead of admitted gameplay and lifecycle commands.
        let mut reads = ObserverReadSlots {
            visibility: MAX_PENDING_READS_PER_KIND.saturating_sub(pending_visibility),
            object_view: MAX_PENDING_READS_PER_KIND.saturating_sub(pending_views),
        };
        for key in self.observer_batch().into_iter().flatten() {
            self.cursor = Some(key);
            self.drive_observer(
                key,
                input,
                network,
                pending_only || fenced_recipients.contains(&key),
                &mut reads,
            )?;
        }
        Ok(())
    }
    pub(super) fn observer_batch(&self) -> [Option<SessionKey>; OBSERVER_PHASES_PER_POLL] {
        // The two ranges are disjoint, so a short round visits each observer once.
        let mut keys = self
            .observers
            .range((self.cursor.map_or(Unbounded, Excluded), Unbounded))
            .chain(
                self.cursor
                    .into_iter()
                    .flat_map(|cursor| self.observers.range(..=cursor)),
            )
            .map(|(&key, _)| key);
        std::array::from_fn(|_| keys.next())
    }
    fn drive_observer(
        &mut self,
        key: SessionKey,
        input: &SimulationInput,
        network: &NetworkThread,
        pending_only: bool,
        reads: &mut ObserverReadSlots,
    ) -> Result<(), VisibilityServiceError> {
        if self.observers[&key].failed.is_some() {
            return Ok(());
        }
        let o = self.observers.get_mut(&key).expect("selected");
        if let Some(p) = &o.publication {
            if p.inflight.is_some() {
                return Ok(());
            }
            let correlation = self.next()?;
            let o = self.observers.get_mut(&key).expect("selected");
            let p = o.publication.as_mut().expect("present");
            let command = NetworkCommand::SendReliableBatch {
                key,
                correlation,
                messages: p.messages.front().expect("nonempty").clone(),
            };
            match network.try_send(command) {
                Ok(()) => p.inflight = Some(correlation),
                Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => {
                    return Err(VisibilityServiceError::NetworkClosed);
                }
            }
            return Ok(());
        }
        if o.query.is_some() || o.view_query.is_some() {
            return Ok(());
        }
        if reads.object_view == 0 && o.view_request.is_some() {
            return Ok(());
        }
        if let Some(request) = o.view_request.take() {
            let correlation = request.correlation;
            match input.try_submit(Command::ObjectView(Box::new(request))) {
                Ok(()) => {
                    o.view_query = Some(correlation);
                    reads.object_view -= 1;
                }
                Err(TrySendError::Full(Command::ObjectView(request))) => {
                    o.view_request = Some(*request)
                }
                Err(TrySendError::Disconnected(_)) => {
                    return Err(VisibilityServiceError::WorkerClosed);
                }
                _ => return Err(VisibilityServiceError::Projection),
            }
            return Ok(());
        }
        if let Some(tick) = o.reset_requested {
            return match self.reset_observer(key, tick) {
                Err(VisibilityServiceError::Busy) => Ok(()),
                result => result,
            };
        }
        if o.retirement_ready() {
            return self.publish_retirement(key);
        }
        if !o.retirements.is_empty()
            || pending_only
            || reads.visibility == 0
            || !o.launches.is_empty()
        {
            return Ok(());
        }
        let correlation = self.next()?;
        let o = self.observers.get_mut(&key).expect("selected");
        let request = VisibilityRequest {
            correlation,
            binding: o.binding,
            limit: self.limits.objects,
            candidates: std::mem::take(&mut o.buffer),
        };
        match input.try_submit(Command::Visibility(Box::new(request))) {
            Ok(()) => {
                o.query = Some(correlation);
                reads.visibility -= 1;
            }
            Err(TrySendError::Full(Command::Visibility(request))) => o.buffer = request.candidates,
            Err(TrySendError::Disconnected(_)) => return Err(VisibilityServiceError::WorkerClosed),
            _ => return Err(VisibilityServiceError::Projection),
        }
        Ok(())
    }
    pub(super) fn publish_retirement(
        &mut self,
        key: SessionKey,
    ) -> Result<(), VisibilityServiceError> {
        let o = self
            .observers
            .get_mut(&key)
            .ok_or(VisibilityServiceError::Stale)?;
        let Retirement {
            entity: id,
            tick,
            keep_in_bag,
            dropped_instance,
            ..
        } = o
            .retirements
            .front()
            .copied()
            .ok_or(VisibilityServiceError::Stale)?;
        let delta = o
            .knowledge
            .stage_retirement(id, tick)
            .map_err(|_| VisibilityServiceError::Stale)?
            .clone();
        let mut messages = Vec::new();
        // The picker keeps the same client object under the new parent.
        if !keep_in_bag {
            if let Some(sent) = o.sent.get(&id) {
                append_deletes(&mut messages, &sent.blueprint);
            } else if let Some(instance_sequence) = dropped_instance {
                // The dropper knows the object even when the first PVS
                // read has not completed before another player picks it up.
                messages.push(ReplicationMessage {
                    queue: 10,
                    bytes: ObjectControl::Delete {
                        object_id: id.0,
                        instance_sequence,
                    }
                    .encode(),
                });
            }
        }
        match self.publish(key, delta.ticket, messages, BTreeMap::new(), delta.removes) {
            Ok(()) => {
                self.observers
                    .get_mut(&key)
                    .expect("retained observer")
                    .retirements
                    .pop_front();
                Ok(())
            }
            Err(error) => {
                self.observers
                    .get_mut(&key)
                    .expect("retained observer")
                    .knowledge
                    .discard_unpublished(delta.ticket)
                    .map_err(|error| VisibilityServiceError::ProjectionDetail {
                        object: id.0,
                        reason: format!("retirement knowledge discard: {error:?}"),
                    })?;
                if error == VisibilityServiceError::Capacity {
                    Ok(())
                } else {
                    Err(error)
                }
            }
        }
    }
    pub(super) fn publish(
        &mut self,
        key: SessionKey,
        ticket: u64,
        messages: Vec<ReplicationMessage>,
        sent: BTreeMap<EntityId, Sent>,
        removes: Vec<EntityId>,
    ) -> Result<(), VisibilityServiceError> {
        self.publish_with_self(key, ticket, messages, sent, removes, None)
    }
    pub(super) fn publish_with_self(
        &mut self,
        key: SessionKey,
        ticket: u64,
        messages: Vec<ReplicationMessage>,
        sent: BTreeMap<EntityId, Sent>,
        removes: Vec<EntityId>,
        self_sent: Option<SelfSent>,
    ) -> Result<(), VisibilityServiceError> {
        let bytes: usize = messages.iter().map(|m| m.bytes.len()).sum();
        if bytes > self.limits.retained_bytes - self.retained_bytes {
            return Err(VisibilityServiceError::Capacity);
        }
        let mut chunks = VecDeque::new();
        let mut chunk = Vec::new();
        let mut size = 0;
        for m in messages {
            if m.bytes.len() > self.limits.batch_bytes {
                return Err(VisibilityServiceError::Capacity);
            }
            if chunk.len() == 256 || size + m.bytes.len() > self.limits.batch_bytes {
                chunks.push_back(std::mem::take(&mut chunk));
                size = 0;
            }
            size += m.bytes.len();
            chunk.push((m.queue, m.bytes));
        }
        if !chunk.is_empty() {
            chunks.push_back(chunk);
        }
        self.record_exposures(key, &sent);
        let o = self.observers.get_mut(&key).expect("selected");
        if chunks.is_empty() {
            if let Some(snapshot) = o.knowledge.commit(ticket).map_err(|error| {
                VisibilityServiceError::ProjectionDetail {
                    object: o.binding.actor.0,
                    reason: format!("empty publication knowledge commit: {error:?}"),
                }
            })? {
                o.buffer = snapshot.candidates;
            }
            for id in removes {
                o.sent.remove(&id);
            }
            o.sent.extend(sent);
            if let Some(sent) = self_sent {
                o.self_sent = Some(sent);
            }
            return Ok(());
        }
        self.retained_bytes += bytes;
        o.publication = Some(Publication {
            self_sent,
            ticket,
            messages: chunks,
            inflight: None,
            sent,
            removes,
            bytes,
        });
        Ok(())
    }
}
pub(super) fn append_deletes(out: &mut Vec<ReplicationMessage>, blueprint: &Blueprint) {
    for description in std::iter::once(&blueprint.description).chain(&blueprint.children) {
        out.push(ReplicationMessage {
            queue: 10,
            bytes: ObjectControl::Delete {
                object_id: description.object_id,
                instance_sequence: description.physics.sequences.instance,
            }
            .encode(),
        });
    }
}

impl VisibilityService {
    /// Let normal observer publications own removal and re-entry sequences.
    pub(crate) fn set_hook_visible(&mut self, id: EntityId, visible: bool) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.hook_visible = Some(visible);
        }
    }
}

impl VisibilityService {
    pub(crate) fn update_hook(
        &mut self,
        description: Arc<bace_wire::ObjectDescription>,
    ) -> Result<(), String> {
        let id = EntityId(description.object_id);
        let old = &self.objects.get(&id).ok_or("unregistered hook")?.blueprint;
        if old.description == description {
            return Ok(());
        }
        if old.description.game.class_id != description.game.class_id || !old.children.is_empty() {
            return Err("inconsistent hook projection".into());
        }
        self.register_object(
            old.incarnation,
            old.revision
                .checked_add(1)
                .ok_or("hook revision exhausted")?,
            old.admitted_tick,
            description,
            vec![],
        )
        .map_err(|e| format!("hook display: {e:?}"))
    }
}

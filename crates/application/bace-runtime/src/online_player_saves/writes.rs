//! Routine submission and uncertain CAS reconciliation retain the exact payload.
use super::*;
use bace_storage_codec::ItemPlacementV2;
use std::collections::BTreeSet;

impl OnlinePlayerSaveService {
    fn routine_participants(
        &self,
        actor: u32,
        snapshots: &[SaveSnapshot],
    ) -> Result<Vec<u32>, String> {
        if let [snapshot] = snapshots
            && snapshot.object_id == actor
        {
            return Ok(vec![actor]);
        }
        let mut participants = BTreeSet::from([actor]);
        for snapshot in snapshots {
            let mut id = snapshot.object_id;
            // Routine captures validate unchanged placement against the durable
            // baseline. Only these changed rows and their ancestors need guards.
            let mut path = [0; 17];
            let mut depth = 0;
            while !participants.contains(&id) {
                let entry = path
                    .get_mut(depth)
                    .ok_or("routine inventory depth or cycle")?;
                let item = self
                    .items
                    .get(&id)
                    .filter(|item| item.owner == actor)
                    .ok_or("routine inventory participant missing or owned by another actor")?;
                let ItemPlacementV2::Contained { container, .. } = item.saved.placement else {
                    return Err("routine inventory participant has no container".into());
                };
                *entry = id;
                depth += 1;
                id = container;
            }
            participants.extend(path[..depth].iter().copied());
        }
        Ok(participants.into_iter().collect())
    }

    pub fn submit_due(
        &mut self,
        handle: &SaveHandle,
        now: Duration,
        draining: bool,
        budget: usize,
    ) -> Result<usize, String> {
        if budget == 0 {
            return Ok(0);
        }
        // The deadline index already orders rows by age and admission.
        // Record each owner's first eligible row once. Bound the number
        // of groups before cloning payloads or marking them in flight.
        let mut owners = BTreeMap::new();
        let mut groups = Vec::new();
        let mut missing_owner = None;
        let expedited = draining || self.players.values().any(|p| p.detached);
        let ready = self
            .dirty
            .ready_by_age((!expedited).then_some(now), |id, since| {
                let item = self.items.get(&id);
                let actor = item.map_or(id, |item| item.owner);
                let Some(player) = self.players.get(&actor) else {
                    missing_owner.get_or_insert(id);
                    return false;
                };
                // The detach command relies on an unchanged baseline until
                // its final capture has been staged or the command rejected.
                if player.detach_pending
                    || (!draining && !player.detached && now < since.saturating_add(SAVE_INTERVAL))
                    || self.captures.iter().any(|capture| capture.actor == actor)
                    || self.writes.contains_key(&actor)
                    || (player.identity.is_some() && item.is_some_and(|i| i.identity.is_none()))
                {
                    return false;
                }
                if let std::collections::btree_map::Entry::Vacant(slot) = owners.entry(actor) {
                    if groups.len() >= budget {
                        return false;
                    }
                    slot.insert(groups.len());
                    groups.push((actor, since, Vec::new()));
                }
                true
            });
        for request in ready {
            let id = request.object_id;
            let actor = self.items.get(&id).map_or(id, |item| item.owner);
            groups[owners[&actor]].2.push(request);
        }
        let mut submitted = 0;
        for (actor, since, snapshots) in groups {
            // The oldest eligible row may have hit the byte limit before dispatch.
            if snapshots.is_empty() {
                continue;
            }
            let p = self.players.get(&actor).ok_or("routine player missing")?;
            let since = self.origin + since;
            let item_identities = snapshots
                .iter()
                .filter_map(|snapshot| self.items.get(&snapshot.object_id)?.identity)
                .collect();
            let participants = match self.routine_participants(actor, &snapshots) {
                Ok(participants) => participants,
                Err(error) => {
                    for snapshot in &snapshots {
                        self.dirty.failed(snapshot).map_err(|e| e.to_string())?;
                    }
                    self.degraded = Some(error);
                    continue;
                }
            };
            let batch = OwnedSaveBatch {
                snapshots,
                participants,
                leases: vec![p.lease],
                actor_identity: p.identity,
                item_identities,
            };
            #[cfg(test)]
            let submitted_at = Instant::now();
            match handle.try_owned_batch(&batch, since) {
                Ok(ticket) => {
                    self.writes.insert(
                        actor,
                        PendingWrite {
                            batch,
                            ticket: Some(ticket),
                            uncertain: false,
                            #[cfg(test)]
                            submitted_at,
                        },
                    );
                    submitted += 1;
                    #[cfg(test)]
                    {
                        self.routine_write_evidence.submitted += 1;
                    }
                }
                Err(e) => {
                    for s in &batch.snapshots {
                        self.dirty.failed(s).map_err(|e| e.to_string())?;
                    }
                    #[cfg(test)]
                    if e == crate::saves::SaveSubmitError::Full {
                        self.routine_write_evidence.queue_full += 1;
                    }
                    self.degraded = Some(e.to_string());
                }
            }
        }
        // Report an orphan without leaving earlier selected rows in flight
        // without tickets, or allowing the orphan to block unrelated saves.
        if let Some(id) = missing_owner {
            let error = format!("routine save owner missing for object {id:#010x}");
            self.degraded = Some(error.clone());
            return Err(error);
        }
        Ok(submitted)
    }
    pub fn poll_writes(&mut self, budget: usize) -> Result<usize, String> {
        let ids: Vec<_> = self
            .writes
            .range((
                std::ops::Bound::Excluded(self.poll_cursor),
                std::ops::Bound::Unbounded,
            ))
            .chain(self.writes.range(..=self.poll_cursor))
            .map(|(&id, _)| id)
            .take(budget)
            .collect();
        let mut completed = 0;
        for id in ids {
            self.poll_cursor = id;
            let pending = self.writes.get_mut(&id).expect("selected pending");
            let Some(ticket) = pending.ticket.as_mut() else {
                continue;
            };
            let report = match ticket.try_recv() {
                Ok(report) => report,
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => continue,
                Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                    pending.ticket = None;
                    pending.uncertain = true;
                    self.degraded = Some("routine reply closed; reconciliation required".into());
                    continue;
                }
            };
            #[cfg(test)]
            {
                let evidence = &mut self.routine_write_evidence;
                evidence.max_started_late_by =
                    evidence.max_started_late_by.max(report.started_late_by);
                // Only a positive lateness identifies the exact start time.
                if let Some(since) = report.dirty_since
                    && !report.started_late_by.is_zero()
                {
                    let started_at = since + SAVE_INTERVAL + report.started_late_by;
                    evidence.measured_starts += 1;
                    evidence.max_submit_to_start = evidence
                        .max_submit_to_start
                        .max(started_at.saturating_duration_since(pending.submitted_at));
                }
                if report.result.is_ok() {
                    evidence.completed += 1;
                } else {
                    evidence.failed += 1;
                }
            }
            pending.ticket = None;
            match report.result {
                Ok(WriteOutcome::Routine(acks)) => {
                    if let Err(e) = self.accept_acks(id, &acks) {
                        self.writes
                            .get_mut(&id)
                            .expect("unresolved write")
                            .uncertain = true;
                        self.degraded = Some(e.clone());
                        return Err(e);
                    }
                    completed += 1;
                }
                Err(SaveFailure::Storage {
                    message,
                    uncertain: false,
                }) => {
                    let pending = self.writes.remove(&id).expect("selected pending");
                    for s in &pending.batch.snapshots {
                        self.dirty.failed(s).map_err(|e| e.to_string())?;
                    }
                    self.degraded = Some(message);
                }
                other => {
                    self.writes
                        .get_mut(&id)
                        .expect("selected pending")
                        .uncertain = true;
                    self.degraded = Some(format!("routine outcome unresolved: {other:?}"));
                }
            }
        }
        Ok(completed)
    }
    pub(super) fn accept_acks(&mut self, actor: u32, acks: &[SaveAck]) -> Result<(), String> {
        let pending = self
            .writes
            .get(&actor)
            .ok_or("routine acknowledgment without request")?;
        let actual: std::collections::BTreeSet<_> = acks
            .iter()
            .map(|a| (a.object_id, a.mutation_revision, a.persisted_version))
            .collect();
        let expected: std::collections::BTreeSet<_> = pending
            .batch
            .snapshots
            .iter()
            .map(|s| (s.object_id, s.mutation_revision, s.expected_version + 1))
            .collect();
        if actual.len() != acks.len() || actual != expected {
            return Err("routine acknowledgment mismatch".into());
        }
        let mut player = None;
        let mut items = Vec::new();
        for s in &pending.batch.snapshots {
            if s.object_id == actor {
                player = Some((
                    PlayerSaveV6::decode(&s.bytes).map_err(|e| e.to_string())?,
                    s.expected_version + 1,
                ));
            } else {
                items.push((
                    s.object_id,
                    bace_storage_codec::ItemSaveV5::decode(&s.bytes).map_err(|e| e.to_string())?,
                    s.expected_version + 1,
                ));
            }
        }
        // Exact all-row receipt preflight above prevents partial acknowledgment.
        for ack in acks {
            self.dirty.acknowledge(ack).map_err(|e| e.to_string())?;
        }
        let p = self
            .players
            .get_mut(&actor)
            .ok_or("routine actor missing")?;
        if let Some((saved, version)) = player {
            p.saved = saved;
            p.version = version;
        }
        if p.notice == p.captured_notice {
            p.first_dirty = None;
        }
        for (id, saved, version) in items {
            let i = self.items.get_mut(&id).ok_or("routine item missing")?;
            self.lifespans.update(&saved.previous);
            i.saved = saved.previous;
            i.source_destination = saved.source_destination;
            i.version = version;
        }
        self.writes.remove(&actor);
        Ok(())
    }
    /// Run on the bounded adapter I/O lane. Cancellation retains the uncertain
    /// request; another call rechecks under the same database writer locks.
    pub async fn resolve_one(
        &mut self,
        store: &bace_db_sqlite::SqliteStore,
    ) -> Result<bool, String> {
        let Some((&id, pending)) = self.writes.iter().find(|(_, p)| p.uncertain) else {
            return Ok(false);
        };
        let result = store
            .resolve_owned_batch(&pending.batch)
            .await
            .map_err(|e| e.to_string())?;
        if let Some(acks) = result {
            self.accept_acks(id, &acks)?;
        } else {
            let pending = self.writes.remove(&id).expect("retained uncertain write");
            for s in &pending.batch.snapshots {
                self.dirty.failed(s).map_err(|e| e.to_string())?;
            }
        }
        Ok(true)
    }
    pub fn retained_write_bytes(&self) -> usize {
        self.writes
            .values()
            .flat_map(|p| &p.batch.snapshots)
            .map(|s| s.bytes.len())
            .sum()
    }
    pub fn byte_limit(&self) -> usize {
        self.byte_limit
    }
}

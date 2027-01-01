//! A gameplay publication fence cancels cold reads, never accepted wire packets.
use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct FencedReads {
    visibility: BTreeMap<u64, SessionKey>,
    views: BTreeMap<u64, SessionKey>,
}

impl VisibilityService {
    /// Existing knowledge and staged creates/removes can change an ordered
    /// gameplay event's audience. A cold query has not selected an audience yet.
    pub(crate) fn pending_for_actor(&self, actor: EntityId) -> bool {
        !self.launches.is_empty()
            || self.observers.values().any(|observer| {
                (observer.knowledge.pending().is_some()
                    || observer.publication.is_some()
                    || observer.reset_requested.is_some()
                    || !observer.retirements.is_empty())
                    && holds_actor(observer, actor)
            })
    }

    pub(crate) fn fence_gameplay_recipients(
        &self,
        actors: &BTreeSet<EntityId>,
        recipients: &mut BTreeSet<SessionKey>,
    ) {
        if !actors.is_empty() {
            recipients.extend(self.observers.iter().filter_map(|(&key, observer)| {
                actors
                    .iter()
                    .any(|&actor| holds_actor(observer, actor))
                    .then_some(key)
            }));
        }
    }

    pub(super) fn fence_recipients(
        &mut self,
        recipients: &BTreeSet<SessionKey>,
    ) -> Result<FencedReads, VisibilityServiceError> {
        let mut reads = FencedReads::default();
        for &key in recipients {
            let Some(observer) = self.observers.get_mut(&key) else {
                continue;
            };
            if observer.view_request.take().is_some() {
                discard_read(observer)?;
            }
            if let Some(correlation) = observer.query {
                reads.visibility.insert(correlation, key);
            }
            if let Some(correlation) = observer.view_query {
                reads.views.insert(correlation, key);
            }
        }
        Ok(reads)
    }
    pub(super) fn accept_unfenced_visibility(
        &mut self,
        reads: &FencedReads,
        actors: &BTreeSet<EntityId>,
        mut outcome: VisibilityOutcome,
    ) -> Result<(), VisibilityServiceError> {
        let Some(&key) = reads.visibility.get(&outcome.correlation) else {
            // Committed or staged audience members already have a read fence.
            // For a fresh observer, postpone just the affected actor's create.
            if !actors.is_empty()
                && let Ok(snapshot) = &mut outcome.result
            {
                snapshot
                    .candidates
                    .retain(|candidate| !actors.contains(&candidate.entity));
            }
            return self.accept_visibility(outcome);
        };
        if let Some(observer) = self
            .observers
            .get_mut(&key)
            .filter(|observer| observer.query == Some(outcome.correlation))
        {
            discard_visibility(observer, outcome)?;
        }
        Ok(())
    }
    pub(super) fn cancel_fenced_view(
        &mut self,
        reads: &FencedReads,
        correlation: u64,
    ) -> Result<bool, VisibilityServiceError> {
        let Some(key) = reads.views.get(&correlation) else {
            return Ok(false);
        };
        if let Some(observer) = self
            .observers
            .get_mut(key)
            .filter(|observer| observer.view_query == Some(correlation))
        {
            discard_read(observer)?;
            observer.view_query = None;
        }
        Ok(true)
    }
    pub fn poll_pending(
        &mut self,
        worker: &SimulationWorker,
        players: &mut PlayerService,
        network: &NetworkThread,
    ) -> Result<(), VisibilityServiceError> {
        if !self.bindings_match(players.entered_bindings()) {
            let bindings: Vec<_> = players.entered_bindings().collect();
            self.unbind_unentered(&bindings);
        }
        // No new observers/queries or projections are started under the fence.
        for observer in self.observers.values_mut() {
            if observer.view_request.take().is_some() {
                discard_read(observer)?;
            }
        }
        for _ in 0..256 {
            let Ok(outcome) = worker.visibility_outcomes().try_recv() else {
                break;
            };
            self.cancel_visibility_read(outcome)?;
        }
        for _ in 0..256 {
            let Ok(outcome) = worker.object_view_outcomes().try_recv() else {
                break;
            };
            self.cancel_view_read(outcome.correlation)?;
        }
        self.drive_pending(&worker.input(), network)
    }
    fn cancel_visibility_read(
        &mut self,
        outcome: VisibilityOutcome,
    ) -> Result<(), VisibilityServiceError> {
        let Some(observer) = self
            .observers
            .values_mut()
            .find(|o| o.query == Some(outcome.correlation))
        else {
            // The generation was unbound; no knowledge or packets survived it.
            return Ok(());
        };
        discard_visibility(observer, outcome)
    }
    fn cancel_view_read(&mut self, correlation: u64) -> Result<(), VisibilityServiceError> {
        let Some(observer) = self
            .observers
            .values_mut()
            .find(|o| o.view_query == Some(correlation))
        else {
            return Ok(());
        };
        discard_read(observer)?;
        observer.view_query = None;
        Ok(())
    }
}
fn holds_actor(observer: &Observer, actor: EntityId) -> bool {
    observer.binding.actor == actor
        || observer.knowledge.knows(actor)
        || observer
            .knowledge
            .pending()
            .is_some_and(|delta| delta.creates.contains(&actor) || delta.removes.contains(&actor))
}
fn discard_visibility(
    observer: &mut Observer,
    outcome: VisibilityOutcome,
) -> Result<(), VisibilityServiceError> {
    if observer.publication.is_some() || observer.knowledge.pending().is_some() {
        return Err(VisibilityServiceError::ProjectionDetail {
            object: observer.binding.actor.0,
            reason: "fenced visibility read overlaps staged knowledge or publication".into(),
        });
    }
    observer.query = None;
    observer.buffer = match outcome.result {
        Ok(snapshot) => snapshot.candidates,
        Err((_, buffer)) => buffer,
    };
    Ok(())
}
fn discard_read(observer: &mut Observer) -> Result<(), VisibilityServiceError> {
    if observer.publication.is_some() {
        return Err(VisibilityServiceError::ProjectionDetail {
            object: observer.binding.actor.0,
            reason: "fenced view discard overlaps publication".into(),
        });
    }
    let ticket = observer
        .knowledge
        .pending()
        .ok_or(VisibilityServiceError::ProjectionDetail {
            object: observer.binding.actor.0,
            reason: "fenced view discard has no staged knowledge".into(),
        })?
        .ticket;
    if let Some(snapshot) = observer
        .knowledge
        .discard_unpublished(ticket)
        .map_err(|error| VisibilityServiceError::ProjectionDetail {
            object: observer.binding.actor.0,
            reason: format!("fenced view knowledge discard: {error:?}"),
        })?
    {
        observer.buffer = snapshot.candidates;
    }
    Ok(())
}

#[cfg(test)]
mod tests;

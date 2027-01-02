//! Immutable visibility evidence. Packet knowledge remains in bace-replication.
use super::*;
use bace_gameplay_api::visibility::{
    VisibilityCandidate, VisibilityOutcome, VisibilityRejection, VisibilityRequest,
    VisibilitySnapshot,
};
impl Kernel {
    // Only coalesce adjacent reads. Even within a tick, an intervening
    // command can change an actor's position, entry fence or cell membership.
    pub(super) fn handle_visibility_requests(
        &mut self,
        mut request: VisibilityRequest,
        capacity: usize,
    ) {
        let entered = |id| self.characters.entered(id);
        let mut pass = self.world.visibility_pass(&entered);
        loop {
            let result = snapshot(
                &self.characters,
                &self.chess,
                &mut pass,
                self.tick,
                request.binding,
                request.limit,
                request.candidates,
            );
            self.visibility_outcomes.push_back(VisibilityOutcome {
                correlation: request.correlation,
                result,
            });
            if self.visibility_outcomes.len() >= capacity {
                break;
            }
            let Some(Command::Visibility(next)) = self
                .commands
                .pop_front_if(|cmd| matches!(cmd, Command::Visibility(_)))
            else {
                break;
            };
            request = *next;
        }
    }
    pub fn peek_visibility_outcome(&self) -> Option<&VisibilityOutcome> {
        self.visibility_outcomes.front()
    }
    pub fn take_visibility_outcome(&mut self) -> Option<VisibilityOutcome> {
        self.visibility_outcomes.pop_front()
    }
    /// Transfer the result and its reusable buffer together. Backpressure or
    /// disconnect returns the same result to the front of the owner queue.
    pub fn deliver_visibility_outcome(
        &mut self,
        deliver: impl FnOnce(VisibilityOutcome) -> Result<(), VisibilityOutcome>,
    ) -> bool {
        let Some(outcome) = self.take_visibility_outcome() else {
            return false;
        };
        if let Err(outcome) = deliver(outcome) {
            self.visibility_outcomes.push_front(outcome);
            return false;
        }
        true
    }
    pub fn has_visibility_work(&self) -> bool {
        !self.visibility_outcomes.is_empty()
            || self
                .commands
                .iter()
                .any(|c| matches!(c, Command::Visibility(_)))
    }
    pub fn visibility_snapshot(
        &mut self,
        binding: CharacterBinding,
        limit: usize,
    ) -> Result<VisibilitySnapshot, VisibilityRejection> {
        self.visibility_snapshot_with_buffer(binding, limit, Vec::new())
            .map_err(|(error, _)| error)
    }
    /// Reuse the returned snapshot buffer on the next query after reliable output
    /// admission. Rejecting a query returns the supplied buffer to its adapter.
    pub fn visibility_snapshot_with_buffer(
        &mut self,
        binding: CharacterBinding,
        limit: usize,
        candidates: Vec<VisibilityCandidate>,
    ) -> Result<VisibilitySnapshot, (VisibilityRejection, Vec<VisibilityCandidate>)> {
        let entered = |id| self.characters.entered(id);
        snapshot(
            &self.characters,
            &self.chess,
            &mut self.world.visibility_pass(&entered),
            self.tick,
            binding,
            limit,
            candidates,
        )
    }
}

fn snapshot(
    characters: &crate::characters::Characters,
    chess: &chess::Boards,
    pass: &mut bace_world::VisibilityPass<'_>,
    tick: u64,
    binding: CharacterBinding,
    limit: usize,
    mut candidates: Vec<VisibilityCandidate>,
) -> Result<VisibilitySnapshot, (VisibilityRejection, Vec<VisibilityCandidate>)> {
    let result = (|| {
        match characters.can_take_complete(binding) {
            Ok(()) | Err(CharacterRegistrationError::DurabilityPending) => {}
            _ => return Err(VisibilityRejection::NotBound),
        }
        pass.candidates(binding.actor, &mut candidates, limit)
            .map_err(|e| match e {
                bace_world::VisibilityError::MissingActor => VisibilityRejection::MissingActor,
                bace_world::VisibilityError::MissingCell => VisibilityRejection::MissingGeometry,
                bace_world::VisibilityError::Capacity => VisibilityRejection::Capacity,
                _ => VisibilityRejection::InvalidState,
            })
    })();
    match result {
        Ok(_) if !chess.include_pieces(&mut candidates, limit) => {
            Err((VisibilityRejection::Capacity, candidates))
        }
        Ok(epoch) => Ok(VisibilitySnapshot {
            binding,
            observer_epoch: epoch,
            tick,
            candidates,
        }),
        Err(error) => Err((error, candidates)),
    }
}

//! Exact immutable visibility evidence survives pressure and owner recovery.
use super::*;
use bace_gameplay_api::visibility::VisibilityOutcome;
#[derive(Default)]
pub struct RecoveredVisibility {
    pub outcomes: Vec<VisibilityOutcome>,
}
impl RecoveredVisibility {
    pub(super) fn has_state(&self) -> bool {
        !self.outcomes.is_empty()
    }
}
pub(super) struct VisibilityReceivers {
    outcomes: mpsc::Receiver<VisibilityOutcome>,
}
pub(super) struct VisibilitySenders {
    outcomes: mpsc::SyncSender<VisibilityOutcome>,
}
pub(super) fn channels(capacity: usize) -> (VisibilitySenders, VisibilityReceivers) {
    let (outcomes, receiver) = mpsc::sync_channel(capacity);
    (
        VisibilitySenders { outcomes },
        VisibilityReceivers { outcomes: receiver },
    )
}
impl VisibilitySenders {
    pub(super) fn flush(&self, kernel: &mut Kernel, budget: usize) {
        for _ in 0..budget {
            if !kernel.deliver_visibility_outcome(|outcome| {
                self.outcomes
                    .try_send(outcome)
                    .map_err(|error| match error {
                        mpsc::TrySendError::Full(outcome)
                        | mpsc::TrySendError::Disconnected(outcome) => outcome,
                    })
            }) {
                break;
            }
        }
    }
}
impl VisibilityReceivers {
    pub(super) fn recover(&self, output: &mut RecoveredVisibility) {
        output.outcomes.extend(self.outcomes.try_iter());
    }
}
impl SimulationWorker {
    pub fn visibility_outcomes(&self) -> &mpsc::Receiver<VisibilityOutcome> {
        &self.visibility.outcomes
    }
}

//! Only a correlated rejection before a proposal can return a prepared corpse.
//! Back off this owner without delaying receipt processing or other simulation work.
use bace_gameplay_api::InventoryRejection;
use bace_simulation::PlayerDeathError;
use std::time::Duration;

#[derive(Default)]
pub(super) struct PreparationRetry {
    attempts: u8,
    due: Duration,
}

impl PreparationRetry {
    pub(super) fn ready(&self, elapsed: Duration) -> bool {
        elapsed >= self.due
    }

    pub(super) fn exhausted(&self) -> bool {
        self.attempts >= 8
    }

    pub(super) fn schedule(
        &mut self,
        error: PlayerDeathError,
        elapsed: Duration,
    ) -> Option<Duration> {
        use PlayerDeathError::*;
        if self.exhausted()
            || !matches!(
                error,
                VitalReserved
                    | HealthBackpressure
                    | Inventory(
                        InventoryRejection::DurabilityPending | InventoryRejection::Capacity
                    )
                    | Registry(InventoryRejection::DurabilityPending)
            )
        {
            return None;
        }
        let delay = Duration::from_millis((50 << self.attempts).min(1000));
        self.attempts += 1;
        self.due = elapsed.saturating_add(delay);
        Some(delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn death_preparation_backoff_waits_for_deadline_and_stops_on_persistent_contention() {
        let mut retry = PreparationRetry::default();
        let mut now = Duration::from_secs(10);
        let error = PlayerDeathError::Registry(InventoryRejection::DurabilityPending);
        for millis in [50, 100, 200, 400, 800, 1000, 1000, 1000] {
            let delay = Duration::from_millis(millis);
            assert_eq!(retry.schedule(error, now), Some(delay));
            now += delay;
            assert!(!retry.ready(now - Duration::from_nanos(1)));
            assert!(retry.ready(now));
        }
        assert_eq!(retry.schedule(error, now), None);
        assert!(retry.exhausted());
    }

    #[test]
    fn death_preparation_never_retries_invalid_state_or_receipts() {
        use PlayerDeathError::*;
        let mut retry = PreparationRetry::default();
        for error in [
            Busy,
            Stale,
            InvalidRespawn,
            Receipt,
            MissingAssets,
            Inventory(InventoryRejection::OwnershipMismatch),
            Registry(InventoryRejection::InvalidState),
        ] {
            assert_eq!(retry.schedule(error, Duration::ZERO), None);
        }
        assert_eq!(
            retry.schedule(VitalReserved, Duration::ZERO),
            Some(Duration::from_millis(50))
        );
    }
}

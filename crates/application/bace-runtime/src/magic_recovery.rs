//! Frozen cast recovery conversion; the caller supplies trusted explicit clocks.
use bace_magic::{CastRecovery, MagicSchool};
use bace_storage_codec::{CombatRecoverySaveV1, FrozenCombatRecoveryV1, SaveCodecError};

/// Player and component captures use the same recovery history. At 30 Hz two
/// snapshots can span more simulation time than the interval between adapter
/// receipts. Persist the slower aging of those two clocks. A retry at the
/// same timestamp must not shorten a lock again.
pub(crate) fn capture_recovery(
    previous: Option<CombatRecoverySaveV1>,
    value: CastRecovery,
    captured_unix_millis: u64,
) -> Result<CombatRecoverySaveV1, SaveCodecError> {
    let mut state = freeze_cast_recovery(value)?;
    if let Some(old) = previous
        && old.state.revision == state.revision
        && let Some(ms) = captured_unix_millis.checked_sub(old.captured_unix_millis)
    {
        let elapsed = ms as f64 / 1000.0;
        state.minimum_remaining = state
            .minimum_remaining
            .max(old.state.minimum_remaining - elapsed);
        state.streak_remaining = state
            .streak_remaining
            .max(old.state.streak_remaining - elapsed);
        state.last_success_age = state
            .last_success_age
            .min(old.state.last_success_age + elapsed);
    }
    let captured = CombatRecoverySaveV1 {
        captured_unix_millis,
        state,
    };
    bace_storage_codec::validate_recovery_transition(previous, Some(captured))?;
    Ok(captured)
}

pub fn freeze_cast_recovery(value: CastRecovery) -> Result<FrozenCombatRecoveryV1, SaveCodecError> {
    value
        .validate()
        .map_err(|_| SaveCodecError::Invalid("cast recovery"))?;
    let frozen = FrozenCombatRecoveryV1 {
        schema_version: 1,
        revision: value.revision,
        minimum_remaining: value.minimum_remaining,
        streak_remaining: value.streak_remaining,
        last_success_school: value.last_success_school.map_or(0, |s| s as u8),
        last_success_age: value.last_success_age,
    };
    frozen.validate()?;
    Ok(frozen)
}
pub fn prepare_cast_recovery(
    value: FrozenCombatRecoveryV1,
) -> Result<CastRecovery, SaveCodecError> {
    value.validate()?;
    Ok(CastRecovery {
        revision: value.revision,
        minimum_remaining: value.minimum_remaining,
        streak_remaining: value.streak_remaining,
        last_success_age: value.last_success_age,
        last_success_school: match value.last_success_school {
            0 => None,
            1 => Some(MagicSchool::War),
            2 => Some(MagicSchool::Life),
            3 => Some(MagicSchool::Creature),
            4 => Some(MagicSchool::Item),
            5 => Some(MagicSchool::Void),
            _ => return Err(SaveCodecError::Invalid("cast school")),
        },
    })
}

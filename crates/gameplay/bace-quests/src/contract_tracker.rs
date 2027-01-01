//! ACE 47edade3 Network/Structure/ContractTracker.cs, Init and CheckAndSetStage.
//! Timer fields carry remaining seconds, including TimeSpan sentinel values.
use crate::{QuestDefinition, QuestEligibility, QuestProgress, QuestTimeError, next_solve};

#[derive(Debug, Clone, Default)]
pub struct ContractFlags {
    pub started: String,
    pub stamped: String,
    pub finished: String,
    pub progress: String,
    pub timer: String,
    pub repeat: String,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct ContractStatus {
    pub stage: u32,
    pub time_when_done: f64,
    pub time_when_repeats: f64,
}

fn seconds(eligibility: QuestEligibility) -> f64 {
    match eligibility {
        QuestEligibility::MissingDefinition | QuestEligibility::MaximumSolves => {
            i64::MAX as f64 / 10_000_000.
        }
        QuestEligibility::Ready => i64::MIN as f64 / 10_000_000.,
        QuestEligibility::Wait { seconds } => f64::from(seconds),
    }
}

impl ContractFlags {
    pub fn names(&self) -> [&str; 6] {
        [
            &self.started,
            &self.stamped,
            &self.finished,
            &self.progress,
            &self.timer,
            &self.repeat,
        ]
    }
    /// Names and lookup keys are normalized by the same quest owner on load.
    pub fn monitors(&self, name: &str) -> bool {
        !name.is_empty() && self.names().contains(&name)
    }
    pub fn evaluate(
        &self,
        now: u32,
        rate: f64,
        progress: impl Fn(&str) -> Option<QuestProgress>,
        definition: impl Fn(&str) -> Option<QuestDefinition>,
    ) -> Result<ContractStatus, QuestTimeError> {
        let get = |name: &str| {
            if name.is_empty() {
                None
            } else {
                progress(name)
            }
        };
        let remaining = |name: &str, row: &QuestProgress| {
            next_solve(definition(name).as_ref(), Some(row), now, rate).map(seconds)
        };
        let mut active = 1;
        if get(&self.started).is_some() || get(&self.stamped).is_some() {
            active = 2;
        }
        let mut time_when_done = 0.;
        if let Some(row) = get(&self.timer) {
            time_when_done = remaining(&self.timer, &row)?;
            active = 2;
        }
        if let Some(row) = get(&self.progress) {
            active = if row.completions > 0 {
                4 + row.completions as u32
            } else {
                2
            };
        }
        let mut stage = if get(&self.finished).is_some() {
            3
        } else {
            active
        };
        let mut time_when_repeats = 0.;
        if let Some(row) = get(&self.repeat) {
            time_when_repeats = remaining(&self.repeat, &row)?;
            // ACE resets to Available and rechecks all four progress flags on expiry.
            stage = if time_when_repeats > 0. { 3 } else { active };
        }
        Ok(ContractStatus {
            stage,
            time_when_done,
            time_when_repeats,
        })
    }
}

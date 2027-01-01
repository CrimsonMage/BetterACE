//! Passive load diagnostics for the provenance of unsaved age.
use super::OnlinePlayerSaveService;
use std::{fmt, time::Duration};

#[derive(Clone, Copy, Default)]
pub(crate) struct RoutineWriteEvidence {
    pub(crate) submitted: u64,
    pub(crate) completed: u64,
    pub(crate) failed: u64,
    pub(crate) queue_full: u64,
    pub(crate) max_started_late_by: Duration,
    pub(crate) measured_starts: u64,
    pub(crate) max_submit_to_start: Duration,
}

#[derive(Clone, Copy)]
enum Wait {
    Critical,
    Capture,
    Write,
    UncertainWrite,
    Detach,
    Eligible,
}

impl fmt::Display for Wait {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Critical => "critical",
            Self::Capture => "capture",
            Self::Write => "write",
            Self::UncertainWrite => "uncertain_write",
            Self::Detach => "detach",
            Self::Eligible => "eligible",
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SaveAgePoint {
    age: Duration,
    actor: u32,
    object: u32,
    wait: Wait,
}

impl fmt::Display for SaveAgePoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}ms/{:#010x}/{:#010x}/{}",
            self.age.as_millis(),
            self.actor,
            self.object,
            self.wait,
        )
    }
}

#[derive(Default)]
pub(crate) struct SaveAgeEvidence {
    pub(crate) notice: Option<SaveAgePoint>,
    pub(crate) retained: Option<SaveAgePoint>,
    pub(crate) frozen: Option<SaveAgePoint>,
    pub(crate) capture: Option<SaveAgePoint>,
}

impl SaveAgeEvidence {
    pub(crate) fn oldest_dirty_age(&self) -> Duration {
        [self.notice, self.retained, self.frozen]
            .into_iter()
            .flatten()
            .map(|point| point.age)
            .max()
            .unwrap_or_default()
    }

    pub(crate) fn record_peaks(&mut self, sample: Self) {
        record(&mut self.notice, sample.notice);
        record(&mut self.retained, sample.retained);
        record(&mut self.frozen, sample.frozen);
        record(&mut self.capture, sample.capture);
    }
}

fn record(peak: &mut Option<SaveAgePoint>, sample: Option<SaveAgePoint>) {
    if let Some(sample) = sample
        && peak.is_none_or(|previous| sample.age > previous.age)
    {
        *peak = Some(sample);
    }
}

impl OnlinePlayerSaveService {
    pub(crate) fn routine_write_evidence(&self) -> RoutineWriteEvidence {
        self.routine_write_evidence
    }

    pub(crate) fn age_evidence(&self, now: Duration) -> SaveAgeEvidence {
        let mut notice = None;
        let mut retained = None;
        for (&actor, player) in &self.players {
            let Some(since) = player.first_dirty else {
                continue;
            };
            // A deferred capture can retain last_capture as an age even when
            // the adapter does not yet have an uncaptured mutation notice.
            let destination = if player.notice > player.captured_notice {
                &mut notice
            } else {
                &mut retained
            };
            if destination.is_none_or(|(oldest, _)| since < oldest) {
                *destination = Some((since, actor));
            }
        }
        let frozen = self
            .players
            .keys()
            .map(|&actor| (actor, actor))
            .chain(self.items.iter().map(|(&id, item)| (id, item.owner)))
            .filter_map(|(object, actor)| {
                let since = self.dirty.dirty_since(object)?;
                Some((since, actor, object))
            })
            .min();
        let capture = self.captures.iter().min_by_key(|job| job.requested);
        let point = |since, actor, object| SaveAgePoint {
            age: now.saturating_sub(since),
            actor,
            object,
            wait: self.age_wait(actor),
        };
        SaveAgeEvidence {
            notice: notice.map(|(since, actor)| point(since, actor, actor)),
            retained: retained.map(|(since, actor)| point(since, actor, actor)),
            frozen: frozen.map(|(since, actor, object)| point(since, actor, object)),
            capture: capture.map(|job| point(job.requested, job.actor, job.actor)),
        }
    }

    fn age_wait(&self, actor: u32) -> Wait {
        let player = &self.players[&actor];
        if player.reserved {
            return Wait::Critical;
        }
        if let Some(write) = self.writes.get(&actor) {
            return if write.uncertain {
                Wait::UncertainWrite
            } else {
                Wait::Write
            };
        }
        if self.captures.iter().any(|job| job.actor == actor) {
            return Wait::Capture;
        }
        if player.detach_pending || player.detached {
            return Wait::Detach;
        }
        Wait::Eligible
    }
}

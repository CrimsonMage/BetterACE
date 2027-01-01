//! Valuable staff spellbook and title changes share routine-save barriers and snapshots.
use super::*;
use crate::staff_spell_saves::{PendingStaffBookSave, StaffBookResolution};
use bace_gameplay_api::staff::{StaffAction, StaffBookTicket};
use bace_simulation::{
    Command, PlayerSnapshotOperation, PlayerSnapshotOutcome, PlayerSnapshotRequest,
};
pub(super) struct BookPending {
    pub ticket: StaffBookTicket,
    phase: BookPhase,
}
enum BookPhase {
    Barrier,
    CaptureReady,
    Capturing(u64),
    Captured(Arc<bace_simulation::PlayerReadSnapshot>, u64),
    Saving {
        save: Box<PendingStaffBookSave<StaffBookTicket>>,
        submitted: bool,
    },
    Owner {
        rows: Option<Vec<bace_persistence::SaveSnapshot>>,
        queued: bool,
    },
}
impl BookPending {
    pub(super) fn new(ticket: StaffBookTicket) -> Self {
        Self {
            ticket,
            phase: BookPhase::Barrier,
        }
    }
    pub(super) fn owns_capture(&self, outcome: &PlayerSnapshotOutcome) -> bool {
        matches!(self.phase,BookPhase::Capturing(c) if c==outcome.correlation)
    }
}
impl GameRuntime {
    pub(in crate::game_runtime::staff) fn accept_staff_book_capture(
        &mut self,
        outcome: PlayerSnapshotOutcome,
        unix: u64,
    ) -> Result<(), String> {
        let p = self
            .staff
            .book
            .as_mut()
            .ok_or("missing staff book capture")?;
        if !p.owns_capture(&outcome) {
            return Err("staff book capture correlation".into());
        }
        match outcome.result {
            Ok(snapshot) => p.phase = BookPhase::Captured(snapshot, unix),
            Err(error) => {
                p.phase = BookPhase::CaptureReady;
                return Err(format!("staff book capture: {error:?}"));
            }
        }
        Ok(())
    }
    pub(in crate::game_runtime::staff) fn poll_staff_book(&mut self) -> Result<(), String> {
        let correlation = self.token()?;
        let Some(p) = &mut self.staff.book else {
            return Ok(());
        };
        let actor = p.ticket.context().actor.0;
        let operation = match &p.ticket {
            StaffBookTicket::Spell(t) => PlayerSnapshotOperation::StaffSpell(t.operation),
            StaffBookTicket::Titles(t) => PlayerSnapshotOperation::StaffTitles(t.operation),
        };
        match &mut p.phase {
            BookPhase::Barrier => {
                if self.online_saves.critical_ready(&[actor])? {
                    self.online_saves.begin_critical(&[actor])?;
                    p.phase = BookPhase::CaptureReady;
                }
            }
            BookPhase::CaptureReady => {
                let c = p.ticket.context();
                if self
                    .simulation
                    .input()
                    .try_submit(Command::PlayerSnapshot(PlayerSnapshotRequest {
                        correlation,
                        binding: bace_gameplay_api::CharacterBinding {
                            actor: c.actor,
                            account: c.account,
                            session: c.session,
                        },
                        operation: Some((operation, p.ticket.before_revision())),
                    }))
                    .is_ok()
                {
                    p.phase = BookPhase::Capturing(correlation);
                }
            }
            BookPhase::Capturing(_) => {}
            BookPhase::Captured(snapshot, unix) => {
                let (baseline, version, lease) = self
                    .online_saves
                    .baseline(actor)
                    .ok_or("staff book baseline missing")?;
                let saved = crate::player_saves::freeze_player_operation_baseline(
                    baseline,
                    snapshot,
                    operation,
                    p.ticket.before_revision(),
                    *unix,
                )
                .map_err(|e| e.to_string())?;
                let mut id = [0; 16];
                id[..8].copy_from_slice(&self.bootstrap.world_owner.epoch().to_le_bytes());
                id[8..].copy_from_slice(&p.ticket.operation().to_le_bytes());
                let mut save = crate::staff_spell_saves::freeze_staff_book(
                    id, &p.ticket, &saved, version, lease,
                )
                .map_err(|e| e.to_string())?;
                save.join_captured_inventory(
                    self.online_saves.operation_inventory_changes(snapshot)?,
                )
                .map_err(|e| e.to_string())?;
                p.phase = BookPhase::Saving {
                    save: Box::new(save),
                    submitted: false,
                };
            }
            BookPhase::Saving { save, submitted } => {
                if !*submitted {
                    match save.submit(&self.saves.handle) {
                        Ok(()) => *submitted = true,
                        Err(crate::saves::SaveSubmitError::Full) => {}
                        Err(error) => return Err(error.to_string()),
                    }
                    return Ok(());
                }
                if let Some(result) = save.poll() {
                    *submitted = false;
                    match result {
                        StaffBookResolution::Uncertain(error) => return Err(error),
                        StaffBookResolution::Rejected { .. } => {
                            p.phase = BookPhase::Owner {
                                rows: None,
                                queued: false,
                            }
                        }
                        StaffBookResolution::Committed { .. } => {
                            let mut rows = save.operation().snapshots.clone();
                            for row in &mut rows {
                                row.expected_version += 1;
                            }
                            p.phase = BookPhase::Owner {
                                rows: Some(rows),
                                queued: false,
                            };
                        }
                    }
                }
            }
            BookPhase::Owner { rows, queued } => {
                if !*queued {
                    let action = match &p.ticket {
                        StaffBookTicket::Spell(t) if rows.is_some() => {
                            StaffAction::SpellCommitted(t.clone())
                        }
                        StaffBookTicket::Spell(t) => StaffAction::SpellRejected(t.clone()),
                        StaffBookTicket::Titles(t) => StaffAction::TitlesResolved {
                            ticket: t.clone(),
                            committed: rows.is_some(),
                        },
                    };
                    if self
                        .simulation
                        .input()
                        .try_submit(Command::Staff(StaffCommand {
                            token: p.ticket.operation(),
                            action,
                        }))
                        .is_ok()
                    {
                        *queued = true;
                    }
                }
            }
        }
        Ok(())
    }
    pub(in crate::game_runtime::staff) fn finish_staff_book(
        &mut self,
        token: u64,
        result: Result<(), bace_gameplay_api::staff::StaffError>,
    ) -> Result<bool, String> {
        let Some(p) = &mut self.staff.book else {
            return Ok(true);
        };
        let BookPhase::Owner { rows, queued } = &mut p.phase else {
            return Err("staff book outcome before durable result".into());
        };
        if token != p.ticket.operation() || !*queued {
            return Err("staff book receipt correlation".into());
        }
        if rows.is_some() && result.is_err()
            || rows.is_none() && result != Err(bace_gameplay_api::staff::StaffError::Stale)
        {
            *queued = false;
            self.staff.failure = Some(format!(
                "staff book owner rejected durable commit: {result:?}"
            ));
            return Ok(false);
        }
        if let Some(rows) = rows {
            self.online_saves.finish_critical(rows)?;
            if let StaffBookTicket::Titles(t) = &p.ticket {
                self.staff.titles = Some(titles::Delivery::new(t));
            }
        } else {
            self.online_saves
                .cancel_critical(&[p.ticket.context().actor.0])?;
        }
        self.staff.book = None;
        Ok(true)
    }
}

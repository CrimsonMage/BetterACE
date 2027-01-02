use super::*;
use bace_gameplay_api::staff::StaffBookTicket;
use bace_replication::{BatchLimits, SessionBatch};
impl GameRuntime {
    // Only called for completed actions. A relog must never receive the
    // previous session's private confirmation.
    fn staff_confirmation(
        &mut self,
        context: ActionContext,
        text: &str,
        limits: BatchLimits,
    ) -> Result<(), String> {
        let Some(r) = self.players.replication(context.actor) else {
            return Ok(());
        };
        if r.binding.account != context.account || r.binding.session != context.session {
            return Ok(());
        }
        let batch = bace_replication::project_staff_response(r.binding, text, 0, limits)
            .map_err(|e| format!("staff confirmation: {e:?}"))?;
        self.staff.output.push_back(
            crate::game_messages::session_batch_command(r.key, batch).map_err(|e| e.to_string())?,
        );
        Ok(())
    }
    fn retain_staff_book(&mut self, ticket: StaffBookTicket) -> Result<(), String> {
        if self.staff.book.is_some()
            || self
                .staff
                .pending
                .as_ref()
                .is_none_or(|p| p.token != ticket.operation() || p.context != ticket.context())
        {
            return Err("staff book proposal correlation".into());
        }
        self.staff.book = Some(spell::BookPending::new(ticket));
        Ok(())
    }
    pub(in crate::game_runtime::staff) fn poll_staff_output(&mut self) -> Result<(), String> {
        let limits = BatchLimits {
            max_messages: 4096,
            max_bytes: self.limits.message_bytes,
            max_message_bytes: self.limits.message_bytes,
            max_string_bytes: 4096,
        };
        for _ in 0..self.limits.work_per_poll {
            self.poll_staff_broadcast_log()?;
            if let Some(command) = self.staff.output.pop_front() {
                if let Err(error) = self.network.try_send(command) {
                    self.staff.output.push_front(match error {
                        std::sync::mpsc::TrySendError::Full(c)
                        | std::sync::mpsc::TrySendError::Disconnected(c) => c,
                    });
                    break;
                }
                continue;
            }
            if self.poll_staff_titles()? {
                continue;
            }
            if self.poll_staff_broadcast()? {
                continue;
            }
            if self.staff.event.is_none() {
                self.staff.event = self.simulation.staff_events().try_recv().ok();
            }
            let Some(event) = self.staff.event.clone() else {
                break;
            };
            if self.accept_player_magic_program_outcome(&event)?
                || self.accept_staff_native_outcome(&event)?
                || self.accept_staff_ban_audit_outcome(&event)?
            {
                self.staff.event = None;
                continue;
            }
            match &event {
                StaffEvent::HouseBarriers { binding, enabled } => {
                    if !self.project_house_barriers(*binding, *enabled, limits)? {
                        break;
                    }
                }
                StaffEvent::TargetQuery(event) => {
                    let r = self
                        .players
                        .replication(event.context.actor)
                        .ok_or("query recipient missing")?;
                    let batch = r
                        .events
                        .project_target_query(r.binding, *event, limits)
                        .map_err(|e| format!("query projection: {e:?}"))?;
                    if !batch.messages.is_empty() {
                        self.staff.output.push_back(
                            crate::game_messages::session_batch_command(r.key, batch)
                                .map_err(|e| e.to_string())?,
                        );
                    }
                }

                StaffEvent::GagProposal(ticket) => {
                    if self.staff.gag.is_some()
                        || self.staff.pending.as_ref().is_none_or(|p| {
                            p.token != ticket.operation || p.context != ticket.context
                        })
                    {
                        return Err("gag proposal correlation".into());
                    }
                    self.staff.gag = Some(gag::GagPending::new(ticket.clone()));
                }
                StaffEvent::Broadcast { .. } => {
                    if !self.retain_staff_broadcast(&event)? {
                        break;
                    }
                }
                StaffEvent::Outcome {
                    token,
                    actor,
                    result,
                } => {
                    let pending = self
                        .staff
                        .pending
                        .as_ref()
                        .ok_or("staff outcome without retained request")?;
                    if *token != pending.token
                        || *actor != Some(pending.context.actor)
                        || !matches!(
                            pending.phase,
                            Phase::Awaiting
                                | Phase::AwaitingForget(_)
                                | Phase::AwaitingTeleport
                                | Phase::AwaitingBarber
                                | Phase::AwaitingOptions
                        )
                    {
                        return Err("staff outcome correlation".into());
                    }
                    let key = pending.key;
                    let sequence = pending.context.sequence;
                    if matches!(pending.phase, Phase::AwaitingOptions) && result.is_ok() {
                        self.staff.pending.as_mut().expect("matched config").phase =
                            Phase::Capture(StaffRequest::RefreshOptions);
                        self.staff.event = None;
                        continue;
                    }
                    let teleport = matches!(pending.phase, Phase::AwaitingTeleport);
                    // ACE DeveloperCommands.BarberShop opens the caller's
                    // own window. Keep this exact receipt until output fits.
                    if matches!(pending.phase, Phase::AwaitingBarber) && result.is_ok() {
                        let binding = bace_gameplay_api::CharacterBinding {
                            session: pending.context.session,
                            actor: pending.context.actor,
                            account: pending.context.account,
                        };
                        if !self.start_barber(key, binding)? {
                            break;
                        }
                    }
                    let gag_receipt = self.staff.gag.is_some();
                    if !self.finish_staff_book(*token, *result)?
                        || !self.finish_staff_gag(*token, *result)?
                    {
                        self.staff.event = None;
                        return Err(self
                            .staff
                            .failure
                            .clone()
                            .expect("retained staff receipt failure"));
                    }
                    if teleport
                        && let Err(error) = result
                        && *error != bace_gameplay_api::staff::StaffError::NotAuthorized
                    {
                        self.staff.pending.as_mut().expect("matched teleport").phase =
                            Phase::Notice(format!("Teleport rejected ({error:?})."));
                        self.staff.event = None;
                        continue;
                    }
                    self.staff.pending = None;
                    if let Err(error) = result
                        && !gag_receipt
                    {
                        if *error == bace_gameplay_api::staff::StaffError::NotAuthorized {
                            // Privileges may have changed after snapshot capture.
                            // GameActionTalk sends no private success or error.
                            self.staff.event = None;
                            continue;
                        } else if *error == bace_gameplay_api::staff::StaffError::Stale {
                            self.diagnostic(
                                "warn",
                                "game.staff_action_stale",
                                &format!(
                                    "session {} generation {} message sequence {}: {error:?}",
                                    key.id, key.generation, sequence
                                ),
                            );
                        } else {
                            self.staff.failure = Some(format!("staff action rejected: {error:?}"));
                        }
                    }
                }
                StaffEvent::SpellProposal(ticket) => {
                    self.retain_staff_book(StaffBookTicket::Spell(ticket.clone()))?
                }
                StaffEvent::TitleProposal(ticket) => {
                    self.retain_staff_book(StaffBookTicket::Titles(ticket.clone()))?
                }
                StaffEvent::PlayerOption {
                    context,
                    text,
                    changed,
                } => {
                    if self.staff.pending.as_ref().is_none_or(|p| {
                        p.context != *context || !matches!(p.phase, Phase::Awaiting)
                    }) {
                        return Err("config confirmation correlation".into());
                    }
                    if *changed {
                        self.online_saves
                            .mark_dirty(context.actor.0, self.last_elapsed)?;
                    }
                    self.staff_confirmation(*context, text, limits)?;
                    self.staff.pending.as_mut().expect("matched config").phase =
                        Phase::AwaitingOptions;
                }
                StaffEvent::QuestLog { context, rows } => {
                    self.quest_report(*context, rows, limits)?
                }
                StaffEvent::Inspection { context, .. } => {
                    let r = self
                        .players
                        .replication(context.actor)
                        .ok_or("staff text recipient missing")?;
                    let batch = bace_replication::project_staff_text(r.binding, &event, limits)
                        .map_err(|e| format!("staff text projection: {e:?}"))?;
                    if !batch.messages.is_empty() {
                        self.staff.output.push_back(
                            crate::game_messages::session_batch_command(r.key, batch)
                                .map_err(|e| e.to_string())?,
                        );
                    }
                }
                StaffEvent::Healed {
                    context, target, ..
                } => {
                    let r = self
                        .players
                        .replication(*target)
                        .ok_or("staff heal recipient missing")?;
                    let batch = bace_replication::project_staff_heal(
                        r.binding,
                        &event,
                        &mut r.properties,
                        limits,
                    )
                    .map_err(|e| format!("staff heal projection: {e:?}"))?;
                    self.staff.output.push_back(
                        crate::game_messages::session_batch_command(r.key, batch)
                            .map_err(|e| e.to_string())?,
                    );
                    self.staff_confirmation(
                        *context,
                        &format!("Restored health, stamina and mana for 0x{:08X}.", target.0),
                        limits,
                    )?;
                }
                StaffEvent::Spellbook {
                    context,
                    spell,
                    learn,
                    changed,
                    ..
                } => {
                    let r = self
                        .players
                        .replication(context.actor)
                        .ok_or("staff spell recipient missing")?;
                    let batch = if let Some(Pending {
                        phase: Phase::AwaitingForget(expected),
                        context: request,
                        key,
                        ..
                    }) = self.staff.pending.as_ref()
                    {
                        if *request != *context
                            || r.key != *key
                            || r.binding.session != context.session
                            || r.binding.account != context.account
                            || *spell != u32::from(*expected)
                            || *learn
                            || !*changed
                        {
                            return Err("player spell removal correlation".into());
                        }
                        // Player.HandleActionMagicRemoveSpellId sends a private
                        // event after mutation. Staff @removespell remains text-only.
                        r.events.project_magic(
                            r.binding,
                            &[bace_wire::MagicEvent::RemoveSpell { spell: *expected }],
                            0,
                            limits,
                        )
                    } else {
                        r.events.project_staff_spellbook(r.binding, &event, limits)
                    }
                    .map_err(|e| format!("spellbook projection: {e:?}"))?;
                    self.staff.output.push_back(
                        crate::game_messages::session_batch_command(r.key, batch)
                            .map_err(|e| e.to_string())?,
                    );
                }
                StaffEvent::Scripts { context, targets } => {
                    let messages =
                        bace_replication::staff_magic::project_staff_scripts(&event, limits)
                            .map_err(|e| format!("staff script projection: {e:?}"))?;
                    let mut grouped = BTreeMap::new();
                    for ((target, _), message) in targets.iter().zip(messages) {
                        grouped
                            .entry(*target)
                            .or_insert_with(Vec::new)
                            .push(message);
                    }
                    let batches: Vec<_> = grouped.into_iter().collect();
                    let mut owners = vec![];
                    for (target, messages) in &batches {
                        if let Some(r) = self.players.replication(*target) {
                            owners.push(
                                crate::game_messages::session_batch_command(
                                    r.key,
                                    SessionBatch {
                                        binding: r.binding,
                                        messages: messages.clone(),
                                    },
                                )
                                .map_err(|e| e.to_string())?,
                            );
                        }
                    }
                    self.retain_observer_messages(batches)?;
                    self.staff.output.extend(owners);
                    self.staff_confirmation(*context, "Buff command completed.", limits)?;
                }
                StaffEvent::Teleported {
                    context,
                    target,
                    after,
                    epoch,
                    velocity,
                    grounded,
                    ..
                } => {
                    // Check observer capacity before advancing canonical stamps.
                    if !self.observer_room(1, 4096) {
                        return Err("staff teleport waits for observer routing capacity".into());
                    }
                    let r = self
                        .players
                        .replication(*target)
                        .ok_or("staff teleport recipient missing")?;
                    if r.properties
                        .current(bace_replication::SequenceKind::ObjectTeleport, 0)
                        .wrapping_add(1)
                        != *epoch
                    {
                        return Err("staff teleport accepted epoch/counter mismatch".into());
                    }
                    let position = bace_wire::PositionPack {
                        position: bace_wire::WirePosition {
                            cell: after.cell,
                            origin: after.origin,
                            rotation: after.rotation,
                        },
                        velocity: Some(*velocity),
                        placement: None,
                        grounded: *grounded,
                        instance_sequence: 0,
                        position_sequence: 0,
                        teleport_sequence: *epoch,
                        force_position_sequence: 0,
                    };
                    let batch = bace_replication::project_staff_teleport(
                        r.binding,
                        &event,
                        position,
                        None,
                        &mut r.properties,
                        limits,
                    )
                    .map_err(|e| format!("staff teleport projection: {e:?}"))?;
                    let owner = crate::game_messages::session_batch_command(r.key, batch.owner)
                        .map_err(|e| e.to_string())?;
                    self.retain_observer_messages(vec![(*target, batch.observers)])?;
                    self.mark_last_observer_visibility_reset();
                    self.staff.output.push_back(owner);
                    let [x, y, z] = after.origin;
                    self.staff_confirmation(
                        *context,
                        &format!(
                            "Teleported to 0x{:08X} [{x:.2}, {y:.2}, {z:.2}].",
                            after.cell
                        ),
                        limits,
                    )?;
                }
            }
            self.staff.event = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pk_privilege_revocation_between_capture_and_execution_releases_the_command() {
        let (_cluster, _directory, mut runtime) =
            Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
        let context = ActionContext {
            actor: bace_types::EntityId(1),
            account: bace_types::AccountId(1),
            session: bace_gameplay_api::SessionId(7),
            sequence: 41,
        };
        runtime.staff.pending = Some(Pending {
            key: SessionKey {
                id: 1,
                generation: 7,
            },
            context,
            token: 91,
            phase: Phase::Awaiting,
        });
        runtime.staff.event = Some(StaffEvent::Outcome {
            token: 91,
            actor: Some(context.actor),
            result: Err(bace_gameplay_api::staff::StaffError::NotAuthorized),
        });
        runtime.poll_staff_output().unwrap();
        assert!(runtime.staff.pending.is_none());
        assert!(runtime.staff.event.is_none());
        assert!(runtime.staff.output.is_empty());
        assert!(runtime.staff.failure.is_none());
        runtime.poll_staff().unwrap();
        runtime.shutdown_staff_workers().unwrap();
        runtime.quiesce(std::time::Duration::ZERO).unwrap();
    }
}

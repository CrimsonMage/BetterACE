//! Authenticated item hand-in. Inventory output and the resident Give
//! continuation follow the same confirmed inventory operation.
mod equipment;
mod feedback;
use super::*;
use crate::npc_persistence::{
    NpcHandInResolution, NpcHandInStageInput, PendingNpcHandIn, freeze_handin_stage,
};
use bace_gameplay_api::{ActionContext, CharacterBinding};
use bace_simulation::NpcHandInRejection as Reject;
use bace_simulation::{
    NpcHandInRequest, NpcHandInTicket, PlayerReadSnapshot, PlayerSnapshotOperation,
    PlayerSnapshotRequest,
};
#[cfg(test)]
mod tests;

fn player_context(
    binding: CharacterBinding,
    message: &bace_transport::ReceivedMessage,
) -> ActionContext {
    ActionContext {
        actor: binding.actor,
        account: binding.account,
        session: binding.session,
        // GameAction's payload counter is unrelated to the ordered transport
        // message sequence shared by movement and other character actions.
        sequence: message.sequence,
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Preparing,
    Approaching,
    Effects,
    Physical,
    Ready,
    Saving,
    Delivering,
    Output,
}
pub(super) struct Use {
    pub binding: CharacterBinding,
    pub key: SessionKey,
    pub result: Option<u32>,
    pub approaching: bool,
    pub failure: Option<bace_gameplay_api::NpcFailure>,
}
pub(super) struct HandIn {
    request: NpcHandInRequest,
    binding: CharacterBinding,
    key: SessionKey,
    phase: Phase,
    ticket: Option<NpcHandInTicket>,
    gear: Option<Box<equipment::Gear>>,
    pub capture: Option<u64>,
    pub snapshot: Option<(Arc<PlayerReadSnapshot>, u64)>,
    pending: Option<PendingNpcHandIn>,
    critical: bool,
    committed: bool,
    coin_change: bool,
    rejection: Option<Reject>,
    offer: Option<feedback::Offer>,
    rows: Vec<bace_persistence::SaveSnapshot>,
}
pub(super) fn accept(
    npc: &mut NpcRuntime,
    online: &mut crate::online_player_saves::OnlinePlayerSaveService,
    event: NpcCoordinatorEvent,
) -> Result<(), (String, NpcCoordinatorEvent)> {
    let source = match &event {
        NpcCoordinatorEvent::Command { source, .. }
        | NpcCoordinatorEvent::HandIn { source, .. }
        | NpcCoordinatorEvent::Held { source, .. } => *source,
        _ => return Err(("NPC hand-in event mismatch".into(), event)),
    };
    let Some(work) = npc.handins.get_mut(&source) else {
        return Err(("NPC hand-in owner missing".into(), event));
    };
    match &event {
        NpcCoordinatorEvent::Command { outcome, .. } => match &outcome.result {
            Ok(R::MovementProgress(false)) if work.phase == Phase::Preparing => {
                work.phase = Phase::Approaching;
            }
            Ok(R::HandIn(ticket)) if work.phase == Phase::Preparing => {
                if ticket.request != work.request {
                    return Err(("NPC hand-in request mismatch".into(), event));
                }
                work.ticket = Some(ticket.clone());
                work.phase = Phase::Ready;
            }
            Ok(R::HandInRejected(reason)) if work.phase == Phase::Preparing => {
                work.rejection = Some(*reason);
                work.phase = Phase::Output;
            }
            Ok(R::HandInEffects(operation)) if work.phase == Phase::Effects => {
                work.gear.as_mut().expect("wearer").operation = Some(operation.clone());
                work.phase = Phase::Ready;
            }
            Ok(R::HandInPrepared(operation)) if work.phase == Phase::Physical => {
                let gear = work.gear.as_mut().expect("wearer");
                gear.operation = Some(operation.clone());
                gear.prepared = true;
                work.phase = Phase::Ready;
            }
            Err(error) if matches!(work.phase, Phase::Effects | Phase::Physical) => {
                work.gear.as_mut().expect("wearer").rejection =
                    Some(format!("NPC equipment rejected: {error:?}"));
                work.phase = Phase::Ready;
            }
            Ok(result @ (R::Applied | R::HandInMotion(_))) if work.phase == Phase::Delivering => {
                if let R::HandInMotion(motion) = result {
                    let Some(gear) = work.gear.as_mut() else {
                        return Err(("unexpected hand-in motion".into(), event));
                    };
                    gear.motion = Some(*motion);
                }
                if work.critical {
                    let result = if work.committed {
                        online.finish_critical_for(&[work.binding.actor.0], &work.rows)
                    } else {
                        online.cancel_critical(&[work.binding.actor.0])
                    };
                    if let Err(error) = result {
                        return Err((error, event));
                    }
                    work.critical = false;
                }
                work.phase = Phase::Output;
            }
            Err(error) if work.phase == Phase::Preparing => {
                npc.failure = Some(format!("NPC hand-in rejected: {error:?}"));
                work.phase = Phase::Output;
            }
            Err(error) => npc.failure = Some(format!("NPC hand-in adoption held: {error:?}")),
            _ => return Err(("NPC hand-in response mismatch".into(), event)),
        },
        NpcCoordinatorEvent::HandIn { resolution, .. } => match resolution.as_ref() {
            NpcHandInResolution::Committed { ticket, .. } => {
                if work.ticket.as_ref() != Some(ticket) {
                    return Err(("NPC hand-in durable ticket mismatch".into(), event));
                }
                work.committed = true;
                work.phase = Phase::Delivering;
            }
            NpcHandInResolution::Rejected { .. } => {
                work.phase = Phase::Delivering;
            }
            NpcHandInResolution::Uncertain(error) => npc.failure = Some(error.clone()),
        },
        NpcCoordinatorEvent::Held { message, .. } => npc.failure = Some(message.clone()),
        _ => return Err(("NPC hand-in event mismatch".into(), event)),
    }
    Ok(())
}
impl GameRuntime {
    pub(in crate::game_runtime) fn npc_session_pending(&self, key: SessionKey) -> bool {
        self.npc
            .reward_output
            .as_ref()
            .is_some_and(|d| d.binding.session.0 == key.generation)
            || self.npc.uses.values().any(|u| u.key == key)
            || self.npc.handins.values().any(|h| h.key == key)
            || self
                .sessions
                .get(&key)
                .and_then(|s| s.loading.as_ref())
                .is_some_and(|l| {
                    self.npc
                        .work
                        .values()
                        .any(|w| w.involves(l.loaded.binding.actor))
                        || self
                            .npc
                            .inventory_output
                            .iter()
                            .any(|d| d.binding.actor == l.loaded.binding.actor)
                })
    }
    pub(in crate::game_runtime) fn handle_npc_message(
        &mut self,
        key: SessionKey,
        message: &bace_transport::ReceivedMessage,
    ) -> Result<super::super::inventory::InventoryIngress, String> {
        use super::super::inventory::InventoryIngress as I;
        use bace_wire::{
            GameActionEnvelope, InventoryAction,
            opcode::{GameActionType as Op, GameMessageOpcode},
        };
        if message
            .bytes
            .get(..4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            != Some(GameMessageOpcode::GameAction.0)
        {
            return Ok(I::Unsupported);
        }
        let envelope = GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
            .map_err(|e| e.to_string())?;
        if !matches!(envelope.action, Op::GiveObjectRequest | Op::Use) {
            return Ok(I::Unsupported);
        }
        let decoded = bace_wire::InventoryRequest::decode(
            envelope.action,
            envelope.payload,
            self.limits.message_bytes,
            0,
        )
        .map_err(|e| e.to_string())?;
        let source = match &decoded.action {
            InventoryAction::Give { target_id, .. } | InventoryAction::Use(target_id) => {
                EntityId(*target_id)
            }
            _ => return Ok(I::Unsupported),
        };
        let pet_give = matches!(decoded.action, InventoryAction::Give { .. })
            .then(|| self.pets.give_message(source))
            .flatten();
        if pet_give.is_none() && self.npc.coordinator.binding(source).is_none() {
            return Ok(I::Unsupported);
        }
        let Some(session) = self.sessions.get(&key) else {
            return Ok(I::Blocked);
        };
        let Some(loading) = &session.loading else {
            return Ok(I::Blocked);
        };
        let binding = loading.loaded.binding;
        if self.draining
            || !self.players.entered(binding.actor)
            || session.disconnected
            || session.terminated
        {
            return Ok(I::Blocked);
        }
        if binding.account != session.account.id || binding.session.0 != key.generation {
            return Err("NPC authenticated session binding".into());
        }
        let hand_in = match decoded.action {
            InventoryAction::Give {
                item_id, amount, ..
            } if amount <= 0 => {
                return self.reject_npc_hand_in(
                    key,
                    binding,
                    source,
                    item_id,
                    Reject::InvalidAmount,
                );
            }
            InventoryAction::Give {
                item_id, amount, ..
            } => Some((EntityId(item_id), amount as u32)),
            InventoryAction::Use(_) => None,
            _ => return Ok(I::Unsupported),
        };
        if self.npc_session_pending(key) {
            return Ok(I::Blocked);
        }
        // A prepared hand-in still owns this source while player capture or
        // output waits. The coordinator can be idle during both windows.
        if self.npc.handins.contains_key(&source) {
            return match hand_in {
                Some((item, _)) => {
                    self.reject_npc_hand_in(key, binding, source, item.0, Reject::Busy)
                }
                None => Ok(I::Blocked),
            };
        }
        if self.npc.coordinator.busy(source)
            || self.npc.uses.contains_key(&source)
            || self.npc.work.contains_key(&source)
            || self.npc.handins.len() == 64
        {
            return Ok(I::Blocked);
        }
        let context = player_context(binding, message);
        if let (Some((item, amount)), Some(message)) = (hand_in, pet_give) {
            return self.handle_pet_give(key, context, source, item, amount, message);
        }
        if let Some((item, amount)) = hand_in
            && let Some(result) =
                self.give_housing_deed(key, binding, message.sequence, source, item, amount)
        {
            return Ok(result);
        }
        let mut event = [0; 16];
        OsRng.fill_bytes(&mut event);
        let operation = self.token()?;
        if self
            .npc
            .coordinator
            .begin_invocation(source, event)
            .is_err()
        {
            return Ok(I::Blocked);
        }
        match hand_in {
            Some((item, count)) => {
                let actor = binding.actor.0;
                let saved = self.online_saves.inventory_baseline(actor, item.0);
                let contents = if saved
                    .is_some_and(|row| row.entity.state.properties.ints.iter().any(|p| p.id == 6))
                {
                    crate::npc_persistence::handin_contents(
                        item.0,
                        self.online_saves
                            .inventory_rows(actor)
                            .map(|row| (&row.entity, &row.placement)),
                    )
                } else {
                    Ok(Vec::new())
                };
                let request = NpcHandInRequest {
                    context,
                    source,
                    item,
                    item_attunement: saved
                        .filter(|_| contents.is_ok())
                        .map(|saved| crate::npc_persistence::handin_attunement(&saved.entity)),
                    contents: contents.unwrap_or_default().into(),
                    count,
                    event,
                    operation,
                };
                self.npc
                    .coordinator
                    .enqueue(
                        source,
                        A::PrepareHandIn {
                            request: request.clone(),
                        },
                    )
                    .map_err(|_| "NPC hand-in admission pressure")?;
                self.npc.handins.insert(
                    source,
                    HandIn {
                        request,
                        binding,
                        key,
                        phase: Phase::Preparing,
                        ticket: None,
                        gear: None,
                        capture: None,
                        snapshot: None,
                        pending: None,
                        critical: false,
                        committed: false,
                        coin_change: false,
                        rejection: None,
                        offer: None,
                        rows: vec![],
                    },
                );
            }
            None => {
                self.npc
                    .coordinator
                    .enqueue(
                        source,
                        A::Use {
                            context,
                            source,
                            event,
                            operation,
                        },
                    )
                    .map_err(|_| "NPC use admission pressure")?;
                self.npc.uses.insert(
                    source,
                    Use {
                        binding,
                        key,
                        result: None,
                        approaching: false,
                        failure: None,
                    },
                );
                self.diagnostic(
                    "info",
                    "game.npc_use_request",
                    &format!(
                        "session {} generation {}: target {:#010x}",
                        key.id, key.generation, source.0,
                    ),
                );
            }
        }
        Ok(I::Accepted)
    }
    fn reject_npc_hand_in(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        source: EntityId,
        item_id: u32,
        reason: Reject,
    ) -> Result<super::super::inventory::InventoryIngress, String> {
        use super::super::inventory::InventoryIngress as I;
        if self.network_output.len() >= self.limits.messages {
            return Ok(I::Blocked);
        }
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("NPC rejection output owner missing")?;
        if replica.key != key || replica.binding != binding {
            return Err("NPC rejection output binding mismatch".into());
        }
        let mut steps = Vec::new();
        let target = super::notifications::npc_name(&self.visibility.service, &self.npc, source);
        feedback::reject(&mut steps, item_id, target, Some(reason));
        let batch = replica
            .events
            .project_inventory(
                binding,
                &steps,
                &mut replica.item_properties,
                bace_wire::ObjectCodecLimits {
                    max_message_bytes: self.limits.message_bytes,
                    max_model_entries: 255,
                    max_children: 255,
                    max_restrictions: 1024,
                    max_motion_commands: 4096,
                    max_string_bytes: 4096,
                },
                bace_replication::BatchLimits {
                    max_messages: self.limits.messages,
                    max_bytes: self.limits.message_bytes,
                    max_message_bytes: self.limits.message_bytes,
                    max_string_bytes: 4096,
                },
            )
            .map_err(|e| format!("NPC rejection projection: {e:?}"))?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(I::Accepted)
    }
    pub(super) fn poll_npc_uses(&mut self) -> Result<(), String> {
        self.npc.use_poll_scratch.clear();
        self.npc.use_poll_scratch.extend(
            self.npc
                .uses
                .iter()
                .filter(|(source, used)| {
                    used.approaching
                        && used.result.is_none()
                        && !self.npc.coordinator.busy(**source)
                })
                .take(self.limits.work_per_poll)
                .map(|(source, used)| (*source, used.binding.actor)),
        );
        for (source, actor) in self.npc.use_poll_scratch.drain(..) {
            self.npc
                .coordinator
                .enqueue(source, A::PollUse { source, actor })
                .map_err(|_| "NPC approach admission pressure".to_owned())?;
        }
        Ok(())
    }
    pub(super) fn poll_npc_handins(&mut self) -> Result<(), String> {
        let ids: Vec<_> = self.npc.handins.keys().copied().collect();
        for source in ids {
            if self.npc.coordinator.busy(source) {
                continue;
            }
            let correlation = self.token()?;
            let work = self.npc.handins.get_mut(&source).expect("retained hand-in");
            if work.phase == Phase::Approaching {
                let cancel = self.draining
                    || self.sessions.get(&work.key).is_none_or(|session| {
                        session.terminated
                            || session.disconnected
                            || session
                                .loading
                                .as_ref()
                                .is_none_or(|l| l.loaded.binding != work.binding)
                    });
                self.npc
                    .coordinator
                    .enqueue(
                        source,
                        A::PollHandIn {
                            source,
                            actor: work.binding.actor,
                            operation: work.request.operation,
                            cancel,
                        },
                    )
                    .map_err(|_| "NPC hand-in approach admission pressure")?;
                work.phase = Phase::Preparing;
                continue;
            }
            if work.phase == Phase::Ready {
                let ticket = work.ticket.as_ref().ok_or("NPC hand-in ticket missing")?;
                let actor = work.binding.actor.0;
                if !work.critical {
                    if !self.online_saves.critical_ready(&[actor])? {
                        continue;
                    }
                    self.online_saves.begin_critical(&[actor])?;
                    work.critical = true;
                }
                if work.snapshot.is_none() {
                    if work.capture.is_none()
                        && self
                            .simulation
                            .input()
                            .try_submit(bace_simulation::Command::PlayerSnapshot(
                                PlayerSnapshotRequest {
                                    correlation,
                                    binding: work.binding,
                                    operation: Some((
                                        PlayerSnapshotOperation::NpcHandIn {
                                            operation: ticket.inventory.operation,
                                        },
                                        ticket.character_revision,
                                    )),
                                },
                            ))
                            .is_ok()
                    {
                        work.capture = Some(correlation);
                    }
                    continue;
                }
                if let Err(error) = self.poll_handin_wearer(source) {
                    // This branch is reachable only before a PendingNpcHandIn
                    // is transferred to the coordinator. A submitted or
                    // uncertain operation stays on its exact receipt path.
                    let work = self.npc.handins.get_mut(&source).expect("retained hand-in");
                    let ticket = work.ticket.as_ref().ok_or("NPC hand-in ticket missing")?;
                    self.npc
                        .coordinator
                        .enqueue_retained(
                            source,
                            A::RejectHandIn {
                                ticket: ticket.clone(),
                            },
                        )
                        .map_err(|_| "NPC hand-in rejection held")?;
                    work.phase = Phase::Delivering;
                    self.npc.failure =
                        Some(format!("NPC hand-in canceled before submission: {error}"));
                }
            } else if work.phase == Phase::Saving
                && let Some(pending) = work.pending.take()
                && let Err(pending) = self.npc.coordinator.enqueue_handin(source, pending)
            {
                work.pending = Some(*pending);
            }
        }
        self.project_npc_handins()
    }
    fn prepare_handin_write(&mut self, source: EntityId) -> Result<(), String> {
        let work = self.npc.handins.get_mut(&source).expect("retained hand-in");
        let ticket = work.ticket.as_ref().ok_or("NPC hand-in ticket missing")?;
        let actor = work.binding.actor.0;
        let (snapshot, unix) = work.snapshot.as_ref().expect("captured hand-in");
        let (baseline, _, lease) = self
            .online_saves
            .baseline(actor)
            .ok_or("NPC hand-in baseline missing")?;
        let (items, others) = if work.gear.is_some() {
            work.freeze_wearer(
                self.bootstrap.world_owner.epoch(),
                &self.online_saves,
                lease,
            )?
        } else {
            let player = crate::player_saves::freeze_player_operation_baseline(
                baseline,
                snapshot,
                PlayerSnapshotOperation::NpcHandIn {
                    operation: ticket.inventory.operation,
                },
                ticket.character_revision,
                *unix,
            )
            .map_err(|e| e.to_string())?;
            let mut others = self.online_saves.operation_inventory_changes(snapshot)?;
            others.retain(|s| {
                !ticket
                    .inventory
                    .proposal
                    .changes
                    .iter()
                    .any(|c| c.after.id.0 == s.object_id)
            });
            others.extend(self.online_saves.inventory_operation_player_row(&player)?);
            let items = self.online_saves.operation_inventory_baselines(snapshot)?;
            (items, others)
        };
        work.offer = items
            .iter()
            .find(|row| row.entity.object_id == work.request.item.0)
            .and_then(|row| {
                feedback::Offer::prepare(
                    &row.entity.state,
                    ticket.accepted_count,
                    &self.assets.material_names,
                )
            });
        work.coin_change = items.iter().any(|item| {
            item.entity.state.weenie_type == 9
                && ticket.inventory.proposal.changes.iter().any(|change| {
                    change.after.id.0 == item.entity.object_id
                        && change
                            .before
                            .as_ref()
                            .is_some_and(|before| before.stack != change.after.stack)
                })
        });
        let positions = BTreeMap::new();
        let (binding, _) = self
            .npc
            .coordinator
            .binding(source)
            .ok_or("NPC hand-in source binding missing")?;
        let mut pending = freeze_handin_stage(NpcHandInStageInput {
            binding,
            world_epoch: self.bootstrap.world_owner.epoch(),
            ticket,
            inventory: crate::game_inventory::InventoryFreezeInput {
                operation_id: "npc-hand-in-replaced",
                proposal: &ticket.inventory.proposal,
                items: &items,
                other_snapshots: &others,
                leases: &[lease],
                storage_views: &[],
                admitted_positions: &positions,
            },
        })
        .map_err(|e| e.to_string())?;
        work.rows = pending.operation().inventory.snapshots.clone();
        if let Some(frozen) = super::source_inventory::prepare(
            &mut self.npc.source_inventory,
            self.world.as_ref().map(|w| &w.regions),
            &self.npc.definitions,
            ticket.checkpoint.inventory.as_ref(),
            self.bootstrap.world_owner.epoch(),
        )? {
            pending
                .attach_source_inventory(&frozen)
                .map_err(|e| e.to_string())?;
        }
        if !crate::npc_service::NpcCoordinator::stage_fits(pending.operation()) {
            return Err("NPC hand-in exceeds coordinator byte capacity".into());
        }
        self.saves
            .handle
            .preflight_npc_stage(pending.operation())
            .map_err(|e| e.to_string())?;
        for row in &mut work.rows {
            row.expected_version += 1;
        }
        work.pending = Some(pending);
        work.phase = Phase::Saving;
        Ok(())
    }

    pub(super) fn project_npc_uses(&mut self) -> Result<(), String> {
        let ready: Vec<_> = self
            .npc
            .uses
            .iter()
            .filter_map(|(source, p)| p.result.map(|code| (*source, code)))
            .collect();
        for (source, code) in ready {
            if self.network_output.len() >= self.limits.messages {
                break;
            }
            let work = &self.npc.uses[&source];
            let replica = self
                .players
                .replication(work.binding.actor)
                .ok_or("NPC use sequence owner absent")?;
            if replica.binding != work.binding || replica.key != work.key {
                return Err("NPC use output binding mismatch".into());
            }
            let objects = bace_wire::ObjectCodecLimits {
                max_message_bytes: self.limits.message_bytes,
                max_model_entries: 255,
                max_children: 255,
                max_restrictions: 1024,
                max_motion_commands: 4096,
                max_string_bytes: 4096,
            };
            let limits = bace_replication::BatchLimits {
                max_messages: self.limits.messages,
                max_bytes: self.limits.message_bytes,
                max_message_bytes: self.limits.message_bytes,
                max_string_bytes: 4096,
            };
            let batch = replica
                .events
                .project_inventory(
                    work.binding,
                    &[bace_replication::InventoryProjection::Simple(
                        bace_wire::SimpleGameEvent::UseDone(code),
                    )],
                    &mut replica.item_properties,
                    objects,
                    limits,
                )
                .map_err(|e| format!("NPC UseDone: {e:?}"))?;
            self.network_output
                .push_back(NetworkCommand::SendOrderedBatch {
                    key: work.key,
                    messages: batch
                        .messages
                        .into_iter()
                        .map(|m| (m.queue, m.bytes))
                        .collect(),
                });
            self.diagnostic(
                if code == 0 { "info" } else { "warn" },
                if code == 0 {
                    "game.npc_use_done"
                } else {
                    "game.npc_use_failed"
                },
                &format!(
                    "session {} generation {}: target {:#010x}, code {:#06x}, cause {:?}",
                    work.key.id, work.key.generation, source.0, code, work.failure
                ),
            );
            self.npc.uses.remove(&source);
        }
        Ok(())
    }
    fn project_npc_handins(&mut self) -> Result<(), String> {
        use bace_replication::InventoryProjection as P;
        let ids: Vec<_> = self
            .npc
            .handins
            .iter()
            .filter_map(|(s, h)| (h.phase == Phase::Output).then_some(*s))
            .collect();
        for source in ids {
            if self.network_output.len() == self.limits.messages {
                break;
            }
            if !self.publish_handin_wearer(source)?
                || self.network_output.len() >= self.limits.messages
            {
                break;
            }
            let work = &self.npc.handins[&source];
            let mut steps = Vec::new();
            let mut removed = Vec::new();
            let accepted = work.committed
                && work
                    .ticket
                    .as_ref()
                    .is_some_and(|ticket| ticket.accepted_count > 0);
            let target =
                super::notifications::npc_name(&self.visibility.service, &self.npc, source);
            let text = work
                .offer
                .as_ref()
                .zip(target)
                .map(|(offer, name)| offer.message(name, accepted));
            let sound = if accepted {
                let message = self.npc_effect(bace_wire::CombatEffect::Sound {
                    object_id: source.0,
                    sound_id: 0x8e, // ACE.Entity/Enum/Sound.cs ReceiveItem
                    volume: 1.0,
                })?;
                if !self.observer_room(1, message.bytes.len()) {
                    break;
                }
                Some(message)
            } else {
                None
            };
            if accepted {
                // ACE Player_Inventory:217–249, 3421–3430, 3555–3618.
                // Only the bag is removed on the wire. All descendant
                // property sequences retire once the batch has succeeded.
                let ticket = work
                    .ticket
                    .as_ref()
                    .ok_or("committed hand-in ticket missing")?;
                let proposal = &ticket.inventory.proposal;
                let root = proposal
                    .changes
                    .iter()
                    .find(|c| c.after.id == work.request.item)
                    .ok_or("committed hand-in root missing")?;
                let item = &root.after;
                if item.place == bace_inventory::ItemPlace::Removed {
                    if work.gear.is_none() {
                        steps.push(P::Remove(item.id));
                    }
                    removed.extend(
                        proposal
                            .changes
                            .iter()
                            .filter(|c| c.after.place == bace_inventory::ItemPlace::Removed)
                            .map(|c| c.after.id),
                    );
                } else {
                    steps.push(P::Stack {
                        item: item.id,
                        quantity: item.stack,
                        value: item
                            .stack
                            .checked_mul(item.unit_value)
                            .ok_or("NPC stack value overflow")?,
                    });
                }
                steps.push(P::PrivateProperty {
                    property: 5,
                    value: bace_wire::PropertyValue::Int(
                        i32::try_from(proposal.actor_burden)
                            .map_err(|_| "NPC actor burden packet bound")?,
                    ),
                });
                if work.coin_change {
                    // ACE Player_Commerce.UpdateCoinValue totals WeenieType.Coin values.
                    let coins = self
                        .online_saves
                        .inventory_rows(work.binding.actor.0)
                        .filter(|i| i.entity.state.weenie_type == 9)
                        .try_fold(0_i32, |total, i| {
                            total.checked_add(
                                i.entity
                                    .state
                                    .properties
                                    .ints
                                    .iter()
                                    .find(|p| p.id == 19)
                                    .map_or(0, |p| p.value),
                            )
                        })
                        .ok_or("NPC actor coin value overflow")?;
                    steps.push(P::PrivateProperty {
                        property: 20,
                        value: bace_wire::PropertyValue::Int(coins),
                    });
                }
                if item.place == bace_inventory::ItemPlace::Removed {
                    steps.push(P::Event(bace_wire::InventoryEvent::PutInContainer {
                        object_id: item.id.0,
                        container_id: source.0,
                        placement: 0,
                        container_type: work.offer.as_ref().map_or(0, |offer| offer.container_type),
                    }));
                }
            }
            if work.committed {
                if let Some(text) = &text {
                    steps.push(P::System {
                        text,
                        chat_type: bace_wire::ChatMessageType::Broadcast as u32,
                    });
                }
                if !accepted {
                    steps.push(P::Event(bace_wire::InventoryEvent::SaveFailed {
                        item_id: work.request.item.0,
                        error: bace_wire::WeenieError::TradeAiRefuseEmote as u32,
                    }));
                }
            } else {
                feedback::reject(&mut steps, work.request.item.0, target, work.rejection);
            }
            let replica = self
                .players
                .replication(work.binding.actor)
                .ok_or("NPC hand-in output owner missing")?;
            if replica.binding != work.binding || replica.key != work.key {
                return Err("NPC hand-in output binding mismatch".into());
            }
            let limits = bace_replication::BatchLimits {
                max_messages: self.limits.messages,
                max_bytes: self.limits.message_bytes,
                max_message_bytes: self.limits.message_bytes,
                max_string_bytes: 4096,
            };
            let batch = replica
                .events
                .project_inventory_with_actor(
                    work.binding,
                    &steps,
                    &mut replica.item_properties,
                    Some(&mut replica.properties),
                    bace_wire::ObjectCodecLimits {
                        max_message_bytes: self.limits.message_bytes,
                        max_model_entries: 255,
                        max_children: 255,
                        max_restrictions: 1024,
                        max_motion_commands: 4096,
                        max_string_bytes: 4096,
                    },
                    limits,
                )
                .map_err(|e| format!("NPC hand-in projection: {e:?}"))?;
            for id in removed {
                replica.item_properties.remove(&id);
            }
            self.network_output
                .push_back(NetworkCommand::SendOrderedBatch {
                    key: work.key,
                    messages: batch
                        .messages
                        .into_iter()
                        .map(|m| (m.queue, m.bytes))
                        .collect(),
                });
            // Same accepted visibility route as authored NPC Sound actions.
            if let Some(sound) = sound {
                self.retain_observer_messages(vec![(source, vec![sound])])?;
            }
            self.npc.handins.remove(&source);
        }
        Ok(())
    }
}

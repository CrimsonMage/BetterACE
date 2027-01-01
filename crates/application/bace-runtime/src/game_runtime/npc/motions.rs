//! NPC motion delivery consumes actual epoch/token callbacks after cold source
//! preparation; no elapsed-time estimate acknowledges an animation completion.
use super::effects::{Owner, Phase};
use super::*;
use crate::npc_motion_assets::{NpcMotionWork, NpcMotionWorker};
use crate::npc_persistence::{NpcServiceCompletionInput, freeze_service_completion};
use crate::npc_service::NpcDurableAdoption;
const MAX_MOTION_START_ATTEMPTS: u16 = 120;
const MAX_STALE_MOTION_REPREPARES: u16 = 3;
pub(super) enum Motion {
    Inspect,
    Inspecting,
    Cold {
        work: Arc<NpcMotionWork>,
        submitted: bool,
    },
    Ready {
        work: Arc<NpcMotionWork>,
        chain: Arc<bace_motion::PreparedMotionChain>,
    },
    Starting {
        work: Arc<NpcMotionWork>,
        chain: Arc<bace_motion::PreparedMotionChain>,
    },
    Running,
    Polling,
    Skip,
    SkipPreview,
    SkipReady,
    SkipSaving,
    Held(String),
}
pub(super) fn awaiting_command(state: &Motion) -> bool {
    matches!(
        state,
        Motion::Inspecting | Motion::Starting { .. } | Motion::Polling | Motion::SkipPreview
    )
}
pub(super) fn accept(
    npc: &mut NpcRuntime,
    source: EntityId,
    outcome: &bace_simulation::NpcServiceOutcome,
    online: &crate::online_player_saves::OnlinePlayerSaveService,
) -> Result<(), String> {
    let work = npc
        .work
        .get_mut(&source)
        .ok_or("NPC motion source missing")?;
    let state = work.motion.as_mut().ok_or("NPC motion owner missing")?;
    match &outcome.result {
        Ok(R::MotionSource {
            actor,
            epoch,
            revision,
            before,
            scale,
        }) if matches!(state, Motion::Inspecting) => {
            let NpcEffect::Service(NpcOperation::Motion {
                target,
                motion,
                extent,
                style,
                substyle,
            }) = work.proposal.effect
            else {
                return Err("NPC motion opcode mismatch".into());
            };
            let authored = if let Some(definition) = npc.definitions.get(actor) {
                definition.source.authored.clone()
            } else {
                Arc::new(
                    online
                        .baseline(actor.0)
                        .ok_or("NPC target motion source unavailable")?
                        .0
                        .player
                        .entity
                        .state
                        .clone(),
                )
            };
            let table = authored
                .properties
                .data_ids
                .iter()
                .find(|p| p.id == 2)
                .ok_or("NPC actor motion table missing")?
                .value;
            *state = Motion::Cold {
                work: Arc::new(NpcMotionWork {
                    source,
                    actor: *actor,
                    ticket: work.proposal.ticket,
                    epoch: *epoch,
                    revision: *revision,
                    table,
                    before: *before,
                    scale: *scale as f32,
                    motion,
                    speed: extent,
                    target,
                    style,
                    substyle,
                }),
                submitted: false,
            };
        }
        Ok(R::MotionStarted(_)) if matches!(state, Motion::Starting { .. }) => {
            work.motion_retries = 0;
            *state = Motion::Running;
        }
        Ok(R::MotionBusy) if matches!(state, Motion::Starting { .. }) => {
            work.motion_retries = work.motion_retries.saturating_add(1);
            if work.motion_retries >= MAX_MOTION_START_ATTEMPTS {
                *state = Motion::Skip;
            } else if let Motion::Starting { work, chain } = state {
                *state = Motion::Ready {
                    work: work.clone(),
                    chain: chain.clone(),
                };
            }
        }
        Ok(R::Checkpoint(checkpoint)) if matches!(state, Motion::SkipPreview) => {
            work.checkpoint = Some(checkpoint.clone());
            work.phase = Phase::Ready;
            *state = Motion::SkipReady;
        }
        Ok(R::MotionProgress(event)) if matches!(state, Motion::Polling) => {
            if let Some(event) = event
                && matches!(
                    event.event,
                    bace_motion::MotionExecutionEvent::Completed
                        | bace_motion::MotionExecutionEvent::Cancelled
                )
            {
                work.owner = Owner::Motion(*event);
                work.phase = Phase::Queued;
                work.motion = None;
            } else {
                *state = Motion::Running;
            }
        }
        // Inventory capture can block after preview takes a journal hold.
        // Retry the exact ticket so the kernel reuses its hold and logical time.
        // Inspection and start fences both precede motion execution.
        Err(bace_gameplay_api::NpcFailure::DurabilityPending)
            if matches!(state, Motion::SkipPreview) =>
        {
            *state = Motion::Skip;
        }
        Err(bace_gameplay_api::NpcFailure::DurabilityPending)
            if matches!(state, Motion::Inspecting | Motion::Starting { .. }) =>
        {
            *state = Motion::Inspect;
        }
        Err(bace_gameplay_api::NpcFailure::Conflict)
            if matches!(state, Motion::Inspecting | Motion::Starting { .. }) =>
        {
            work.motion_retries = work.motion_retries.saturating_add(1);
            *state = if work.motion_retries >= MAX_STALE_MOTION_REPREPARES {
                Motion::Skip
            } else {
                Motion::Inspect
            };
        }
        Err(error) => {
            let phase = match state {
                Motion::Inspecting => "inspect",
                Motion::Starting { .. } => "start",
                Motion::Polling => "poll",
                Motion::SkipPreview => "skip preview",
                _ => "unexpected",
            };
            let message = format!(
                "NPC motion owner held: {error:?}; phase {phase}, source {:#010x}, target {:?}, ticket {}",
                source.0, work.proposal.context.target, work.proposal.ticket
            );
            *state = Motion::Held(message.clone());
            npc.failure = Some(message);
        }
        _ => return Err("NPC motion phase/result mismatch".into()),
    }
    Ok(())
}
impl GameRuntime {
    pub(super) fn poll_npc_motion_worker(&mut self) -> Result<(), String> {
        if self.npc.motion_unexpected.is_some() {
            return Err("unmatched NPC motion completion retained".into());
        }
        if let Some(worker) = &self.npc.motion_worker
            && let Some(result) = worker.poll()?
        {
            let source = result.work.source;
            let Some(work) = self.npc.work.get_mut(&source) else {
                self.npc.motion_unexpected = Some(result);
                return Err("NPC motion result source missing".into());
            };
            if work.proposal.ticket != result.work.ticket
                || !matches!(&work.motion,Some(Motion::Cold{work,submitted:true})if Arc::ptr_eq(work,&result.work))
            {
                self.npc.motion_unexpected = Some(result);
                return Err("NPC motion result ticket mismatch".into());
            }
            work.motion = Some(match result.result {
                // No animation started. Use the normal durable skipped-action
                // checkpoint, without synthesizing a completion or pose.
                Ok(None) => Motion::Skip,
                Ok(Some(chain)) => Motion::Ready {
                    work: result.work,
                    chain,
                },
                Err(error) => {
                    self.npc.failure = Some(error.clone());
                    Motion::Held(error)
                }
            });
        }
        Ok(())
    }
    pub(super) fn poll_npc_motion(&mut self, source: EntityId) -> Result<(), String> {
        if self.npc.coordinator.busy(source) {
            return Ok(());
        }
        let work = self
            .npc
            .work
            .get_mut(&source)
            .ok_or("NPC motion work missing")?;
        work.phase = Phase::Preparing;
        let state = work.motion.get_or_insert(Motion::Inspect);
        match state {
            Motion::Inspect => {
                self.npc
                    .coordinator
                    .enqueue(
                        source,
                        A::InspectMotion {
                            proposal: work.proposal.clone(),
                        },
                    )
                    .map_err(|_| "NPC motion inspection pressure")?;
                *state = Motion::Inspecting;
            }
            Motion::Cold {
                work: request,
                submitted,
            } if !*submitted => {
                if self.npc.motion_worker.is_none() {
                    self.npc.motion_worker =
                        Some(NpcMotionWorker::start(self.bootstrap.assets.clone())?);
                }
                if self
                    .npc
                    .motion_worker
                    .as_ref()
                    .expect("NPC motion worker")
                    .submit(request.clone())
                    .is_ok()
                {
                    *submitted = true;
                }
            }
            Motion::Ready {
                work: request,
                chain,
            } => {
                self.npc
                    .coordinator
                    .enqueue(
                        source,
                        A::BeginPreparedMotion {
                            proposal: work.proposal.clone(),
                            actor: request.actor,
                            epoch: request.epoch,
                            revision: request.revision,
                            before: request.before,
                            chain: chain.clone(),
                        },
                    )
                    .map_err(|_| "NPC motion begin pressure")?;
                *state = Motion::Starting {
                    work: request.clone(),
                    chain: chain.clone(),
                };
            }
            Motion::Skip => {
                self.npc
                    .coordinator
                    .enqueue(
                        source,
                        A::PreviewSkippedMotion {
                            proposal: work.proposal.clone(),
                        },
                    )
                    .map_err(|_| "NPC motion skip preview pressure")?;
                *state = Motion::SkipPreview;
            }
            Motion::SkipReady => {
                let (binding, workflow_version) = self
                    .npc
                    .coordinator
                    .binding(source)
                    .ok_or("NPC motion skip binding missing")?;
                let leases = work
                    .proposal
                    .context
                    .target
                    .and_then(|actor| {
                        self.online_saves
                            .baseline(actor.0)
                            .map(|(_, _, lease)| lease)
                    })
                    .into_iter()
                    .collect();
                let pending = freeze_service_completion(NpcServiceCompletionInput {
                    binding,
                    workflow_version,
                    world_epoch: self.bootstrap.world_owner.epoch(),
                    proposal: work.proposal.clone(),
                    checkpoint: work
                        .checkpoint
                        .as_ref()
                        .ok_or("NPC motion skip checkpoint missing")?
                        .clone(),
                    leases,
                })
                .map_err(|e| e.to_string())?;
                work.frozen = Some((
                    pending,
                    NpcDurableAdoption::SkippedMotion {
                        proposal: work.proposal.clone(),
                    },
                ));
                work.phase = Phase::Saving;
                *state = Motion::SkipSaving;
                let ticket = work.proposal.ticket;
                let retries = work.motion_retries;
                self.diagnostic(
                    "warn",
                    "game.npc_motion_skipped",
                    &format!(
                        "source {:#010x}, ticket {}, failed starts {}; advancing ACE-conditional motion through durable stage",
                        source.0, ticket, retries
                    ),
                );
            }
            Motion::Running => {
                self.npc
                    .coordinator
                    .enqueue(
                        source,
                        A::PollMotion {
                            proposal: work.proposal.clone(),
                        },
                    )
                    .map_err(|_| "NPC motion callback pressure")?;
                *state = Motion::Polling;
            }
            Motion::Held(error) => return Err(error.clone()),
            _ => {}
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::online_player_saves::OnlinePlayerSaveService;
    use bace_gameplay_api::{NpcContext, NpcFailure};
    use bace_simulation::{NpcServiceOutcome, NpcSourceCheckpoint};
    use tokio::time::Instant;

    fn fixture(motion: Motion) -> (NpcRuntime, EntityId, OnlinePlayerSaveService) {
        let source = EntityId(0x8000_0001);
        let proposal = NpcProposal {
            ticket: 7,
            context: NpcContext {
                source,
                target: None,
                operation: 1,
            },
            effect: NpcEffect::Service(NpcOperation::Motion {
                target: false,
                motion: 0x1300_00aa,
                extent: 1.0,
                style: None,
                substyle: None,
            }),
        };
        let mut npc = NpcRuntime::new();
        let mut work = super::super::effects::Work::new(proposal);
        work.motion = Some(motion);
        work.phase = Phase::Preparing;
        npc.work.insert(source, work);
        let online = OnlinePlayerSaveService::new(1, 1024, Instant::now()).unwrap();
        (npc, source, online)
    }

    #[test]
    fn durability_fence_retries_the_same_skip_until_a_checkpoint_arrives() {
        let (mut npc, source, online) = fixture(Motion::SkipPreview);
        let proposal = npc.work[&source].proposal.clone();
        for correlation in 1..=5 {
            let pending = NpcServiceOutcome {
                correlation,
                result: Err(NpcFailure::DurabilityPending),
            };
            accept(&mut npc, source, &pending, &online).unwrap();
            let work = npc.work.get_mut(&source).unwrap();
            assert_eq!(work.proposal, proposal);
            assert!(matches!(work.motion, Some(Motion::Skip)));
            assert!(matches!(work.phase, Phase::Preparing));
            assert_eq!(work.motion_retries, 0);
            assert!(work.checkpoint.is_none() && work.frozen.is_none());
            assert!(npc.failure.is_none());
            work.motion = Some(Motion::SkipPreview);
        }
        let checkpoint = NpcSourceCheckpoint {
            inventory: None,
            location: None,
            properties: None,
            source_quests: None,
            archive: None,
            source,
            active_operation: proposal.context.operation,
            invocations: vec![],
            logical_now: 2.0,
            event_id: [7; 16],
            key_version: 1,
            random_position: 0,
            vm: bace_emotes::NativeCheckpoint {
                order: 0,
                remaining: 100,
                work: vec![],
                pending: vec![],
                detached: vec![],
            },
            pending: vec![],
        };
        let preview = NpcServiceOutcome {
            correlation: 6,
            result: Ok(R::Checkpoint(checkpoint)),
        };
        accept(&mut npc, source, &preview, &online).unwrap();
        let work = &npc.work[&source];
        assert!(matches!(work.motion, Some(Motion::SkipReady)));
        assert!(matches!(work.phase, Phase::Ready));
        assert_eq!(work.checkpoint.as_ref().unwrap().source, source);
        assert!(work.frozen.is_none() && work.committed.is_none());
    }

    #[test]
    fn skip_conflicts_and_unexpected_post_start_fences_still_hold() {
        for (motion, error) in [
            (Motion::SkipPreview, NpcFailure::Conflict),
            (Motion::Polling, NpcFailure::DurabilityPending),
        ] {
            let (mut npc, source, online) = fixture(motion);
            let outcome = NpcServiceOutcome {
                correlation: 1,
                result: Err(error),
            };
            accept(&mut npc, source, &outcome, &online).unwrap();
            let work = &npc.work[&source];
            assert!(matches!(work.motion, Some(Motion::Held(_))));
            assert!(work.checkpoint.is_none() && work.frozen.is_none());
            assert!(npc.failure.is_some());
        }
    }

    #[test]
    fn transient_start_conflicts_reinspect_then_skip_without_lifecycle_hold() {
        let (mut npc, source, online) = fixture(Motion::Inspecting);
        let conflict = NpcServiceOutcome {
            correlation: 1,
            result: Err(NpcFailure::Conflict),
        };
        for attempt in 1..=MAX_STALE_MOTION_REPREPARES {
            accept(&mut npc, source, &conflict, &online).unwrap();
            let work = npc.work.get_mut(&source).unwrap();
            assert_eq!(work.motion_retries, attempt);
            if attempt == MAX_STALE_MOTION_REPREPARES {
                assert!(matches!(work.motion, Some(Motion::Skip)));
            } else {
                assert!(matches!(work.motion, Some(Motion::Inspect)));
                work.motion = Some(Motion::Inspecting);
            }
            assert!(npc.failure.is_none());
        }
    }
}

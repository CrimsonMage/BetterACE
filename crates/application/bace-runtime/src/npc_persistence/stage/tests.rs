use super::*;
use bace_gameplay_api::NpcContext;
use bace_types::EntityId;
fn pending() -> PendingNpcStage {
    PendingNpcStage {
        operation: NpcStageOperation {
            inventory: PlacementOperation {
                operation_id: "npc:synthetic:0".into(),
                snapshots: vec![SaveSnapshot {
                    object_id: 0x50000001,
                    mutation_revision: 5,
                    expected_version: 7,
                    bytes: vec![1],
                }],
                participants: vec![0x50000001],
                leases: vec![],
                changes: vec![],
                storage_views: vec![],
            },
            workflow: NpcWorkflowUpdate {
                invocation: [1; 16],
                world_epoch: 3,
                expected_version: 0,
                checkpoint: vec![2],
            },
        },
        proposal: NpcProposal {
            ticket: 1,
            context: NpcContext {
                source: EntityId(2),
                target: Some(EntityId(0x50000001)),
                operation: 1,
            },
            effect: bace_simulation::NpcEffect::Experience {
                actor: EntityId(0x50000001),
                credit: bace_character::ExperienceCredit {
                    before_revision: 4,
                    after_revision: 5,
                    before_available: 10,
                    after_available: 20,
                },
            },
        },
        adoption: NpcStageAdoption::Effect(NpcCompletion::Applied { post_delay: 1.5 }),
        receiver: None,
        uncertain: false,
        terminal: false,
    }
}
fn reply(p: &mut PendingNpcStage, result: Result<WriteOutcome, SaveFailure>) -> NpcStageResolution {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    p.receiver = Some(receiver);
    sender
        .send(SaveReport {
            result,
            dirty_since: None,
            started_late_by: std::time::Duration::ZERO,
        })
        .unwrap();
    p.poll().unwrap()
}
#[test]
fn uncertain_stage_cannot_be_rolled_back_by_a_later_rejection() {
    let mut p = pending();
    let id = p.operation.inventory.operation_id.clone();
    let bytes = p.operation.workflow.checkpoint.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    p.receiver = Some(receiver);
    drop(sender);
    assert!(matches!(
        p.poll(),
        Some(NpcStageResolution::Uncertain { .. })
    ));
    assert!(matches!(
        reply(
            &mut p,
            Err(SaveFailure::Storage {
                message: "disconnected".into(),
                uncertain: false
            })
        ),
        NpcStageResolution::Uncertain { .. }
    ));
    assert!(!p.terminal);
    assert_eq!(p.operation.inventory.operation_id, id);
    assert_eq!(p.operation.workflow.checkpoint, bytes);
    let result = reply(
        &mut p,
        Ok(WriteOutcome::Valuable(OperationOutcome::AlreadyCommitted)),
    );
    let NpcStageResolution::Committed {
        proposal,
        adoption,
        acknowledgments,
    } = result
    else {
        panic!("resolved committed stage")
    };
    assert_eq!(proposal, p.proposal);
    assert_eq!(adoption, p.adoption);
    assert_eq!(
        acknowledgments,
        vec![SaveAck {
            object_id: 0x50000001,
            mutation_revision: 5,
            persisted_version: 8
        }]
    );
    assert!(p.terminal);
}
#[test]
fn mismatched_receipt_never_releases_a_stage_and_definite_initial_rejection_can() {
    let mut p = pending();
    let wrong = OperationOutcome::Committed(vec![SaveAck {
        object_id: 0x50000001,
        mutation_revision: 4,
        persisted_version: 8,
    }]);
    assert!(matches!(
        reply(&mut p, Ok(WriteOutcome::Valuable(wrong))),
        NpcStageResolution::Uncertain { .. }
    ));
    assert!(!p.terminal);
    let exact = OperationOutcome::Committed(vec![SaveAck {
        object_id: 0x50000001,
        mutation_revision: 5,
        persisted_version: 8,
    }]);
    assert!(matches!(
        reply(&mut p, Ok(WriteOutcome::Valuable(exact))),
        NpcStageResolution::Committed { .. }
    ));
    assert!(p.terminal);
    let mut rejected = pending();
    assert!(matches!(
        reply(
            &mut rejected,
            Err(SaveFailure::Storage {
                message: "CAS conflict before write".into(),
                uncertain: false
            })
        ),
        NpcStageResolution::Rejected { .. }
    ));
    assert!(rejected.terminal);
}

fn retired_source() -> PendingNpcStage {
    use bace_storage_codec::{
        NpcSourceArchiveV3, NpcWorkflowSaveV1, NpcWorkflowSaveV3,
        npc_values_v1::NpcContextV1,
        npc_workflow_v1::{NpcInvocationSaveV1, NpcScheduledRowV1},
    };
    let mut stage = pending();
    let source = 0x8000133c;
    stage.proposal.context.source = EntityId(source);
    stage.proposal.context.target = None;
    stage.proposal.effect =
        bace_simulation::NpcEffect::Service(bace_gameplay_api::NpcOperation::DeleteSelf);
    stage.adoption = NpcStageAdoption::Effect(NpcCompletion::Applied { post_delay: 0. });
    let mut checkpoint = NpcWorkflowSaveV3::from(NpcWorkflowSaveV1 {
        invocation: stage.operation.workflow.invocation,
        source,
        program_hash: [4; 32],
        content_generation: [5; 32],
        logical_now: 1.,
        event_id: [2; 16],
        key_version: 1,
        random_position: 1,
        active_operation: 1,
        invocations: vec![NpcInvocationSaveV1 {
            operation: 1,
            event_id: [2; 16],
            key_version: 1,
            random_position: 1,
        }],
        stage: 0,
        completed: false,
        next_order: 1,
        remaining_instructions: 100,
        scheduled: vec![NpcScheduledRowV1 {
            inline: true,
            depth: 0,
            set: 0,
            action: 0,
            due: 1.,
            order: 1,
            context: NpcContextV1 {
                source,
                target: None,
                operation: 1,
            },
        }],
        pending: vec![],
        detached: vec![],
        effects: vec![],
    });
    checkpoint.source_template = 100;
    checkpoint.source_version = 1;
    checkpoint.archive = Some(NpcSourceArchiveV3 {
        source,
        player: false,
        creature: false,
        cell: 0xbd4b0002,
        position: [1., 2., 3.],
        heading: 0.,
        property_revision: 1,
        properties: vec![],
    });
    stage.operation.workflow.checkpoint = checkpoint.encode().unwrap();
    stage.operation.inventory.participants = vec![source];
    stage.operation.inventory.snapshots[0].object_id = source;
    stage
        .operation
        .inventory
        .changes
        .push(bace_persistence::PlacementChange {
            item: source,
            expected: None,
            destination: bace_persistence::DurableItemPlace::Removed,
        });
    stage
}

#[tokio::test]
async fn delete_self_uses_the_world_epoch_and_retries_the_exact_removal_after_timeout() {
    use crate::saves::{SaveBackend, SaveWorkerConfig, spawn_save_worker};
    use bace_persistence::WorldPlacementOperation;
    use std::sync::{Arc, Mutex};
    #[derive(Clone, Default)]
    struct Backend(Arc<Mutex<Vec<WorldPlacementOperation>>>);
    impl SaveBackend for Backend {
        async fn world_placement(
            &self,
            op: &WorldPlacementOperation,
        ) -> Result<OperationOutcome, SaveFailure> {
            let mut seen = self.0.lock().unwrap();
            seen.push(op.clone());
            if seen.len() == 1 {
                Err(SaveFailure::Timeout)
            } else {
                Ok(OperationOutcome::AlreadyCommitted)
            }
        }
        async fn routine(&self, _: &[SaveSnapshot]) -> Result<Vec<SaveAck>, SaveFailure> {
            panic!("unexpected routine save")
        }
        async fn valuable(
            &self,
            _: &str,
            _: &[SaveSnapshot],
        ) -> Result<OperationOutcome, SaveFailure> {
            panic!("missing world epoch")
        }
    }
    let backend = Backend::default();
    let worker = spawn_save_worker(backend.clone(), SaveWorkerConfig::default()).unwrap();
    let mut stage = retired_source();
    assert!(matches!(
        worker.handle.try_npc_stage(stage.operation()),
        Err(SaveSubmitError::Invalid)
    ));
    for attempt in 0..2 {
        stage.submit(&worker.handle).unwrap();
        let result = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if let Some(result) = stage.poll() {
                    break result;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        if attempt == 0 {
            assert!(matches!(result, NpcStageResolution::Uncertain { .. }));
        } else {
            assert!(matches!(result, NpcStageResolution::Committed { .. }));
        }
    }
    assert!(stage.submit(&worker.handle).is_err());
    worker.handle.close();
    worker.task.await.unwrap();
    let seen = backend.0.lock().unwrap();
    assert_eq!(seen.len(), 2);
    for operation in seen.iter() {
        assert_eq!(operation.world_epoch, 3);
        assert_eq!(
            operation.inventory.operation_id,
            stage.operation.inventory.operation_id
        );
        assert_eq!(
            operation.inventory.snapshots,
            stage.operation.inventory.snapshots
        );
        assert_eq!(
            operation.inventory.changes,
            stage.operation.inventory.changes
        );
    }
}

#[test]
fn delete_self_requires_the_matching_source_archive_and_removal() {
    let mut stage = retired_source();
    stage.operation.inventory.changes[0].item += 1;
    assert!(stage.retirement_epoch().is_err());
    let mut stage = retired_source();
    stage.proposal.context.source = EntityId(42);
    assert!(stage.retirement_epoch().is_err());
    let mut stage = retired_source();
    stage.operation.workflow.invocation = [9; 16];
    assert!(stage.retirement_epoch().is_err());
    let mut stage = retired_source();
    stage.operation.inventory.snapshots.clear();
    stage.operation.inventory.changes.clear();
    assert_eq!(stage.retirement_epoch().unwrap(), None);
}

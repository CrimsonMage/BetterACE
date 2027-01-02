use super::*;
mod fixture;
mod output;
use crate::saves::{SaveBackend, SaveFailure, SaveWorkerConfig, spawn_save_worker};
use bace_persistence::{OperationOutcome, PlacementOperation, SaveAck};
use fixture::*;
use std::{collections::VecDeque, sync::Mutex, time::Duration};

#[tokio::test]
async fn rejected_capture_releases_exact_inventory_owner_and_critical_baseline() {
    let (mut kernel, mut online, work) = fixture();
    let actor = work.binding.actor.0;
    let backend = Backend::default();
    let worker = spawn_save_worker(backend.clone(), SaveWorkerConfig::default()).unwrap();
    let mut service = InventoryService::new();
    assert!(service.stage(work).is_ok());
    service
        .poll_with(&mut online, &worker.handle, 100, |_| panic!())
        .unwrap();
    service
        .poll_with(&mut online, &worker.handle, 101, |command| {
            assert!(matches!(command, Command::PlayerSnapshot(_)));
            Ok(())
        })
        .unwrap();
    service
        .accept_capture(
            PlayerSnapshotOutcome {
                correlation: 101,
                result: Err(bace_simulation::CharacterRegistrationError::DurabilityPending),
            },
            10_000,
        )
        .unwrap();
    assert!(service.blocked().is_some());
    service
        .poll_with(&mut online, &worker.handle, 102, |command| {
            kernel
                .try_enqueue(command)
                .map_err(|command| Box::new(TrySendError::Full(command)))
        })
        .unwrap();
    assert!(service.blocked().is_none());
    service
        .poll_with(&mut online, &worker.handle, 103, |command| {
            kernel
                .try_enqueue(command)
                .map_err(|command| Box::new(TrySendError::Full(command)))
        })
        .unwrap();
    let outcome = (0..4)
        .find_map(|_| {
            kernel.step().unwrap();
            kernel.take_inventory_outcome()
        })
        .expect("exact rejection receipt");
    service.accept_outcome(outcome).unwrap();
    service
        .poll_with(&mut online, &worker.handle, 104, |_| panic!())
        .unwrap();
    assert!(!service.take_completion().unwrap().committed);
    assert!(!service.requires_drain());
    assert!(online.critical_ready(&[actor]).unwrap());
    assert!(backend.seen.lock().unwrap().is_empty());
    worker.handle.close();
    worker.task.await.unwrap();
}
#[derive(Clone, Default)]
struct Backend {
    seen: Arc<Mutex<Vec<PlacementOperation>>>,
    answers: Arc<Mutex<VecDeque<u8>>>,
}
impl SaveBackend for Backend {
    async fn placement(&self, op: &PlacementOperation) -> Result<OperationOutcome, SaveFailure> {
        self.seen.lock().unwrap().push(op.clone());
        match self.answers.lock().unwrap().pop_front().unwrap_or(0) {
            1 => Err(SaveFailure::Timeout),
            2 => Err(SaveFailure::Storage {
                message: "definite rejection after uncertain prior attempt".into(),
                uncertain: false,
            }),
            _ => Ok(OperationOutcome::Committed(
                op.snapshots
                    .iter()
                    .map(|s| SaveAck {
                        object_id: s.object_id,
                        mutation_revision: s.mutation_revision,
                        persisted_version: s.expected_version + 1,
                    })
                    .collect(),
            )),
        }
    }
    async fn world_placement(
        &self,
        op: &bace_persistence::WorldPlacementOperation,
    ) -> Result<OperationOutcome, SaveFailure> {
        self.placement(&op.inventory).await
    }
    async fn routine(&self, _: &[SaveSnapshot]) -> Result<Vec<SaveAck>, SaveFailure> {
        panic!("wrong lane")
    }
    async fn valuable(&self, _: &str, _: &[SaveSnapshot]) -> Result<OperationOutcome, SaveFailure> {
        panic!("unfenced write")
    }
}
#[tokio::test]
async fn split_preserves_unsaved_ui_and_retries_exact_bytes_before_owner_adoption() {
    let (mut kernel, mut online, work) = fixture();
    let actor = work.binding.actor;
    let binding = work.binding;
    assert!(
        kernel
            .read_player_operation_snapshot(
                binding,
                PlayerSnapshotOperation::Inventory(work.operation.ticket.operation + 1),
                work.operation.actor_revision
            )
            .is_err()
    );
    let backend = Backend::default();
    backend.answers.lock().unwrap().extend([1, 2, 0]);
    let worker = spawn_save_worker(backend.clone(), SaveWorkerConfig::default()).unwrap();
    let mut service = InventoryService::new();
    assert!(service.stage(work).is_ok());
    let mut pressure = 3;
    let mut uncertain = 0;
    let mut token = 100;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            token += 1;
            let result = service.poll_with(&mut online, &worker.handle, token, |command| {
                if matches!(command, Command::Inventory(_)) && pressure > 0 {
                    pressure -= 1;
                    return Err(Box::new(TrySendError::Full(command)));
                }
                kernel
                    .try_enqueue(command)
                    .map_err(|c| Box::new(TrySendError::Full(c)))
            });
            if let Err(error) = result {
                assert!(
                    matches!(
                        service.pending.as_ref().unwrap().phase,
                        Phase::Saving { .. }
                    ),
                    "{error}"
                );
                uncertain += 1;
                assert!(service.reject_unsubmitted(token + 1).is_err());
                service.retry();
            }
            if service.completion.is_some() {
                break;
            }
            assert_eq!(
                online.baseline(actor.0).unwrap().1,
                3,
                "baseline cannot advance before adoption"
            );
            kernel.step().unwrap();
            while let Some(capture) = kernel.take_player_snapshot_outcome() {
                assert!(capture.result.is_ok(), "{:?}", capture.result.err());
                service.accept_capture(capture, 10_000).unwrap();
            }
            while let Some(outcome) = kernel.take_inventory_outcome() {
                service.accept_outcome(outcome.clone()).unwrap();
                assert!(service.accept_outcome(outcome).is_err());
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(uncertain, 2);
    assert_eq!(pressure, 0);
    let completion = service.take_completion().unwrap();
    assert!(completion.committed);
    output::assert_complete_output(&completion);
    assert!(!service.requires_drain());
    assert!(kernel.inventory_item(SOURCE).unwrap().stack == 3);
    assert_eq!(kernel.inventory_item(FRESH).unwrap().revision, 1);
    assert_eq!(online.baseline(actor.0).unwrap().1, 4);
    {
        let seen = backend.seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        for pair in seen.windows(2) {
            assert_eq!(pair[0].operation_id, pair[1].operation_id);
            assert_eq!(pair[0].snapshots, pair[1].snapshots);
            assert_eq!(pair[0].participants, pair[1].participants);
            assert_eq!(pair[0].leases, pair[1].leases);
            assert_eq!(pair[0].changes, pair[1].changes);
        }
        let quantities = [SOURCE, FRESH].map(|id| {
            let row = seen[0]
                .snapshots
                .iter()
                .find(|s| s.object_id == id.0)
                .unwrap();
            let item = bace_storage_codec::ItemSaveV5::decode(&row.bytes).unwrap();
            item.entity
                .state
                .properties
                .ints
                .iter()
                .find(|p| p.id == 12)
                .unwrap()
                .value
        });
        assert_eq!(quantities, [3, 2]);
        assert_eq!(quantities.iter().sum::<i32>(), 5);
        let saved = bace_storage_codec::PlayerSaveV6::decode(
            &seen[0]
                .snapshots
                .iter()
                .find(|s| s.object_id == actor.0)
                .unwrap()
                .bytes,
        )
        .unwrap();
        assert_eq!(saved.ui.spellbook_filters, 3);
        assert_eq!(saved.player.entity.mutation_revision, 3);
    }
    {
        let rows = backend.seen.lock().unwrap();
        let new = bace_storage_codec::ItemSaveV5::decode(
            &rows[0]
                .snapshots
                .iter()
                .find(|s| s.object_id == FRESH.0)
                .unwrap()
                .bytes,
        )
        .unwrap();
        let old = bace_storage_codec::ItemSaveV5::decode(
            &rows[0]
                .snapshots
                .iter()
                .find(|s| s.object_id == SOURCE.0)
                .unwrap()
                .bytes,
        )
        .unwrap();
        assert!(
            new.entity.state.properties.strings.is_empty(),
            "split must use fresh factory data"
        );
        assert_eq!(
            old.entity.state.properties.strings[0].value,
            "instance-only mutation"
        );
        assert!(
            matches!(new.placement,bace_storage_codec::ItemPlacementV2::Contained{container,slot:2,equipped:0,..}if container==actor.0)
        );
        assert_eq!(kernel.inventory_item(FRESH).unwrap().stack, 2);
    }
    assert!(kernel.read_player_snapshot(binding).is_ok());
    worker.handle.close();
    worker.task.await.unwrap();
}
#[tokio::test]
async fn unsubmitted_cancellation_waits_for_exact_owner_ack_and_releases_baseline() {
    let (mut kernel, mut online, work) = fixture();
    let actor = work.binding.actor;
    let backend = Backend::default();
    let worker = spawn_save_worker(backend.clone(), SaveWorkerConfig::default()).unwrap();
    let mut service = InventoryService::new();
    assert!(service.stage(work).is_ok());
    // A kill reward owns this same baseline before inventory reaches its barrier.
    online.begin_critical(&[actor.0]).unwrap();
    for correlation in 97..100 {
        service
            .poll_with(&mut online, &worker.handle, correlation, |_| panic!())
            .unwrap();
        assert!(service.blocked().is_none());
        assert!(online.critical_ready(&[actor.0]).is_err());
        assert!(backend.seen.lock().unwrap().is_empty());
    }
    online.cancel_critical(&[actor.0]).unwrap();
    service
        .poll_with(&mut online, &worker.handle, 100, |_| panic!())
        .unwrap();
    service.reject_unsubmitted(101).unwrap();
    assert!(online.critical_ready(&[actor.0]).is_err());
    service
        .poll_with(&mut online, &worker.handle, 102, |command| {
            kernel
                .try_enqueue(command)
                .map_err(|c| Box::new(TrySendError::Full(c)))
        })
        .unwrap();
    kernel.step().unwrap();
    let mut outcome = kernel.take_inventory_outcome().unwrap();
    outcome.correlation += 1;
    outcome = *service.accept_outcome(outcome).unwrap_err();
    outcome.correlation -= 1;
    service.accept_outcome(outcome).unwrap();
    service
        .poll_with(&mut online, &worker.handle, 103, |_| panic!())
        .unwrap();
    assert!(!service.take_completion().unwrap().committed);
    assert!(online.critical_ready(&[actor.0]).unwrap());
    assert!(backend.seen.lock().unwrap().is_empty());
    assert!(kernel.inventory_item(SOURCE).is_some());
    worker.handle.close();
    worker.task.await.unwrap();
}

#[test]
fn split_at_queued_player_revision_preserves_the_routine_save_and_age() {
    let (mut kernel, mut online, work) = fixture_with_queued_capture(true);
    let actor = work.binding.actor.0;
    let snapshot = kernel
        .read_player_operation_snapshot(
            work.binding,
            PlayerSnapshotOperation::Inventory(work.operation.ticket.operation),
            work.operation.actor_revision,
        )
        .unwrap();
    online.begin_critical(&[actor]).unwrap();
    let save = freezing::freeze(&work, &snapshot, 10_100, &online).unwrap();
    let mut rows = save.operation().snapshots.clone();
    assert!(rows.iter().all(|s| s.object_id != actor));
    assert!(rows.iter().any(|s| s.object_id == SOURCE.0));
    assert!(rows.iter().any(|s| s.object_id == FRESH.0));
    for row in &mut rows {
        row.expected_version += 1;
    }
    online.finish_critical_for(&[actor], &rows).unwrap();
    assert_eq!(online.baseline(actor).unwrap().1, 3);
    assert!(!online.player_clean(actor));
    let age = online.age_evidence(Duration::from_secs(7));
    assert_eq!(age.oldest_dirty_age(), Duration::from_secs(6));
    assert!(age.frozen.is_some());
}

#[test]
fn split_cannot_rewrite_held_quantity_even_with_balanced_proposal() {
    let (mut kernel, mut online, mut work) = fixture();
    let binding = work.binding;
    let snapshot = kernel
        .read_player_operation_snapshot(
            binding,
            PlayerSnapshotOperation::Inventory(work.operation.ticket.operation),
            work.operation.actor_revision,
        )
        .unwrap();
    online.begin_critical(&[binding.actor.0]).unwrap();
    assert!(freezing::freeze(&work, &snapshot, 10_000, &online).is_ok());
    let source = work
        .operation
        .ticket
        .proposal
        .changes
        .iter_mut()
        .find(|c| c.after.id == SOURCE)
        .unwrap();
    // A stale before count of four instead of five still balances with
    // a two-unit split and two-unit remainder. The owner snapshot must win.
    source.before.as_mut().unwrap().stack = 4;
    source.after.stack = 2;
    assert_eq!(
        freezing::freeze(&work, &snapshot, 10_000, &online)
            .err()
            .as_deref(),
        Some("inventory stack baseline mismatch")
    );
    online.cancel_critical(&[binding.actor.0]).unwrap();
}

#[test]
fn split_never_freezes_different_binding_properties_from_the_held_stack() {
    let (mut kernel, mut online, mut work) = fixture();
    let binding = work.binding;
    let snapshot = kernel
        .read_player_operation_snapshot(
            binding,
            PlayerSnapshotOperation::Inventory(work.operation.ticket.operation),
            work.operation.actor_revision,
        )
        .unwrap();
    online.begin_critical(&[binding.actor.0]).unwrap();
    for (id, value) in [(33, 1), (33, -2), (114, 1), (114, 2)] {
        let fresh = work.fresh.as_mut().unwrap();
        crate::game_inventory::set(&mut fresh.frozen.entity.state.properties.ints, id, value);
        assert_eq!(
            freezing::freeze(&work, &snapshot, 10_000, &online)
                .err()
                .as_deref(),
            Some("inventory stack binding mismatch")
        );
        work.fresh
            .as_mut()
            .unwrap()
            .frozen
            .entity
            .state
            .properties
            .ints
            .retain(|p| p.id != id);
    }
    assert!(freezing::freeze(&work, &snapshot, 10_000, &online).is_ok());
    online.cancel_critical(&[binding.actor.0]).unwrap();
}

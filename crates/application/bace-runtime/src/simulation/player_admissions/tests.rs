use super::*;
use bace_character::{CharacterProgression, ProgressionTables, RankTable};
use bace_gameplay_api::{CharacterBinding, SessionId, UiError};
use bace_simulation::{OwnedUiState, PlayerEnteredRequest, synthetic_scenario};
use bace_types::{AccountId, EntityId};

#[test]
fn entered_receipts_batch_four_then_preserve_the_fifth_across_backpressure() {
    let mut kernel = synthetic_scenario(5, 0).unwrap();
    let rank = RankTable::new(&[0, 10, 100]).unwrap();
    let tables = Arc::new(ProgressionTables {
        attributes: rank.clone(),
        vitals: rank.clone(),
        trained_skills: rank.clone(),
        specialized_skills: rank,
    });
    let requests = [3_u32, 1, 4, 2, 5].map(|actor| {
        let binding = CharacterBinding {
            actor: EntityId(actor),
            account: AccountId(u64::from(actor)),
            session: SessionId((79 << 32) | u64::from(actor)),
        };
        let progression = CharacterProgression::new(&[], tables.clone(), 0, 0).unwrap();
        assert!(kernel.register_character(binding, progression).is_ok());
        kernel
            .register_character_ui(
                binding,
                OwnedUiState {
                    state: Default::default(),
                    known_spells: vec![],
                    component_templates: vec![],
                    entered: false,
                },
            )
            .unwrap();
        PlayerEnteredRequest {
            correlation: u64::from(actor),
            binding,
        }
    });
    for request in requests {
        kernel.enqueue(Command::PlayerEntered(request)).unwrap();
    }
    let (senders, receivers) = channels(PLAYER_ADMISSION_BATCH);
    kernel.step().unwrap();
    assert_eq!(kernel.queued_commands(), 1);
    kernel.step().unwrap();
    assert_eq!(kernel.queued_commands(), 1);
    senders.flush(&mut kernel, PLAYER_ADMISSION_BATCH);
    assert!(kernel.peek_player_entered_outcome().is_none());

    kernel.step().unwrap();
    senders.flush(&mut kernel, PLAYER_ADMISSION_BATCH);
    let fifth = requests[4];
    let retained = kernel.peek_player_entered_outcome().unwrap();
    assert_eq!(
        (retained.correlation, retained.binding),
        (fifth.correlation, fifth.binding)
    );
    let batch: Vec<_> = receivers
        .entered
        .try_iter()
        .map(|r| (r.correlation, r.binding, r.result))
        .collect();
    assert_eq!(
        batch,
        requests[..4]
            .iter()
            .map(|r| (r.correlation, r.binding, Ok(())))
            .collect::<Vec<_>>()
    );

    senders.flush(&mut kernel, PLAYER_ADMISSION_BATCH);
    let outcome = receivers.entered.try_recv().unwrap();
    assert_eq!(
        (outcome.correlation, outcome.binding, outcome.result),
        (fifth.correlation, fifth.binding, Ok(()))
    );
    assert!(kernel.peek_player_entered_outcome().is_none());

    let mut stale = fifth;
    stale.correlation += 1;
    stale.binding.session.0 -= 1 << 32;
    kernel.enqueue(Command::PlayerEntered(stale)).unwrap();
    kernel.step().unwrap();
    senders.flush(&mut kernel, PLAYER_ADMISSION_BATCH);
    let outcome = receivers.entered.try_recv().unwrap();
    assert_eq!(
        (outcome.correlation, outcome.binding, outcome.result),
        (stale.correlation, stale.binding, Err(UiError::Ownership))
    );
    assert!(receivers.entered.try_recv().is_err());
}

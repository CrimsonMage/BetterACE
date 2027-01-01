//! The test supplies synthetic receipts. SQLite integration tests cover
//! transactions, payments and retention.
use bace_gameplay_api::social::SocialIdentity;
use bace_gameplay_api::{ActionContext, CharacterBinding, HousingRequest, SessionId};
use bace_housing::*;
use bace_simulation::{HousingReceipt, HousingRegistration};
use bace_social::SocialPresence;
use bace_types::{AccountId, EntityId};
use std::sync::Arc;
fn actor() -> HousingActor {
    HousingActor {
        actor: EntityId(1),
        account: 1,
        level: 100,
        monarch: false,
        allegiance_rank: 0,
        account_age_seconds: 0,
        previous_purchase: 0,
        owns_house: true,
        in_range: true,
    }
}
fn context(sequence: u32) -> ActionContext {
    ActionContext {
        session: SessionId(1),
        account: AccountId(1),
        actor: EntityId(1),
        sequence,
    }
}
#[test]
fn permissions_and_offline_due_effects_wait_for_exact_committed_receipts() {
    let mut kernel = bace_simulation::synthetic_scenario(1, 0).unwrap();
    let ranks = bace_character::RankTable::new(&[0, 10]).unwrap();
    let character = bace_character::CharacterProgression::new(
        &[],
        Arc::new(bace_character::ProgressionTables {
            attributes: ranks.clone(),
            vitals: ranks.clone(),
            trained_skills: ranks.clone(),
            specialized_skills: ranks,
        }),
        0,
        0,
    )
    .unwrap();
    kernel
        .register_character(
            CharacterBinding {
                session: SessionId(1),
                account: AccountId(1),
                actor: EntityId(1),
            },
            character,
        )
        .unwrap();
    let player = EntityId(1);
    kernel
        .register_social_presence(presence(player.0), Default::default())
        .unwrap();
    kernel
        .register_chat_eligibility(player, Default::default())
        .unwrap();
    kernel
        .register_player_death_state(
            player,
            bace_simulation::PlayerDeathState {
                protection_elapsed: Some(50.),
                ..Default::default()
            },
        )
        .unwrap();
    let house = EntityId(100);
    let state = HousingState {
        house,
        revision: 1,
        owner: Some(EntityId(1)),
        allegiance_monarch: None,
        generation: 1,
        purchased_at: 1,
        period_start: 1,
        rent_due: 2,
        interval_seconds: 30 * 86400,
        maintenance_free: false,
        open: false,
        storage_open: false,
        hooks_visible: true,
        guests: vec![],
        rent: vec![HousePayment {
            template: 273,
            required: 10,
            paid: 0,
        }],
    };
    let view = state.open_view(EntityId(1), true).unwrap();
    kernel
        .register_housing(HousingRegistration {
            slumlord: EntityId(101),
            state: state.clone(),
            rules: PurchaseRules {
                minimum_level: 0,
                requires_monarch: false,
                minimum_rank: 0,
                account_age_seconds: 0,
                cooldown_seconds: 0,
                apartment: false,
                buy: vec![],
            },
            owner_account: Some(1),
        })
        .unwrap();
    let operation = kernel
        .propose_housing(context(1), HousingRequest::SetOpen(true), actor(), &[], 1)
        .unwrap();
    assert!(!kernel.housing_state(house).unwrap().open);
    let ticket = kernel.take_housing_proposal().unwrap();
    assert_eq!(ticket.operation, operation);
    // A delayed storage write must retain its exact player snapshot revision.
    // Both age and protection timers are due while the reservation is live.
    let revision = kernel.character(player).unwrap().revision();
    for _ in 0..310 {
        kernel.step().unwrap();
    }
    assert_eq!(kernel.character(player).unwrap().revision(), revision);
    assert_eq!(kernel.social_player_age(player), Some(0));
    assert_eq!(
        kernel
            .player_death_state(player)
            .unwrap()
            .protection_elapsed,
        Some(50.)
    );
    let mut receipt = HousingReceipt {
        operation,
        house,
        revision: ticket.proposal.after.revision,
        generation: ticket.proposal.after.generation,
        owner: ticket.proposal.after.owner,
    };
    receipt.revision += 1;
    assert!(kernel.confirm_housing_committed(receipt).is_err());
    assert_eq!(kernel.housing_state(house).unwrap(), &state);
    receipt.revision -= 1;
    kernel.confirm_housing_committed(receipt).unwrap();
    kernel.step().unwrap();
    assert_eq!(kernel.social_player_age(player), Some(10));
    assert_eq!(
        kernel
            .player_death_state(player)
            .unwrap()
            .protection_elapsed,
        None
    );
    assert!(kernel.housing_state(house).unwrap().open);
    assert!(
        kernel
            .housing_state(house)
            .unwrap()
            .validate_view(view)
            .is_err()
    );
    assert_eq!(kernel.next_housing_rent(3), Some(house));
    let operation = kernel
        .propose_due_housing_rent(house, 3, true, true)
        .unwrap()
        .unwrap();
    let ticket = kernel.take_housing_proposal().unwrap();
    assert!(kernel.housing_state(house).unwrap().owner.is_some());
    kernel.retry_housing(operation).unwrap();
    assert_eq!(kernel.take_housing_proposal().unwrap(), ticket);
    kernel
        .confirm_housing_committed(HousingReceipt {
            operation,
            house,
            revision: ticket.proposal.after.revision,
            generation: ticket.proposal.after.generation,
            owner: None,
        })
        .unwrap();
    assert!(kernel.housing_state(house).unwrap().owner.is_none());
    assert!(!kernel.housing_permits(house, actor(), true));
    assert!(kernel.next_housing_rent(100).is_none());
}

fn presence(id: u32) -> SocialPresence {
    SocialPresence {
        identity: SocialIdentity {
            character: EntityId(id),
            account: AccountId(id as u64),
            name: format!("Player{id}"),
        },
        access: 0,
        online: true,
        appear_offline: false,
        afk: false,
        gagged: false,
        olthoi: false,
        no_olthoi_talk: false,
        ignore_fellowship_requests: false,
        auto_accept_fellowship: false,
        share_fellowship_loot: false,
        society: 0,
        listen_allegiance: true,
        listen_general: true,
        listen_trade: true,
        listen_lfg: true,
        listen_roleplay: true,
        listen_society: true,
    }
}

#[test]
fn offline_eviction_requires_a_bounded_generation_and_a_correlated_receipt() {
    use bace_simulation::{Command, HousingAction, HousingCommand, HousingDecision};
    let mut kernel = bace_simulation::synthetic_scenario(1, 0).unwrap();
    let notify = |generation| {
        Command::Housing(Box::new(HousingCommand {
            correlation: 91,
            action: HousingAction::Evict {
                house: EntityId(0x70000001),
                generation,
            },
        }))
    };
    assert!(kernel.try_enqueue(notify(0)).is_err());
    assert!(kernel.try_enqueue(notify(u64::MAX)).is_err());
    assert!(kernel.try_enqueue(notify(17)).is_ok());
    assert!(kernel.pop_housing_outcome().is_none());
    kernel.step().unwrap();
    let outcome = kernel.pop_housing_outcome().unwrap();
    assert_eq!(outcome.correlation, 91);
    assert!(matches!(outcome.result, Ok(HousingDecision::Finished)));
    assert!(kernel.pop_housing_outcome().is_none());
}

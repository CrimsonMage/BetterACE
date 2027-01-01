use super::*;
use crate::kernel::magic_components_fixture;
#[test]
fn held_valuable_save_keeps_age_revision_stable_then_accrues_all_elapsed_time() {
    let mut k = magic_components_fixture::component_kernel(16);
    let actor = EntityId(1);
    k.social.chat_eligibility.insert(
        actor,
        (
            bace_social::ChatEligibility {
                player_age_seconds: 40,
                ..Default::default()
            },
            0,
        ),
    );
    k.tick = 30;
    k.sync_social_age().unwrap();
    assert_eq!(k.social_player_age(actor), Some(41));
    let revision = k.character(actor).unwrap().revision();
    k.characters.reserve_death(actor, 99).unwrap();
    k.tick = 330;
    k.sync_social_age().unwrap();
    assert_eq!(k.social_player_age(actor), Some(41));
    assert_eq!(k.character(actor).unwrap().revision(), revision);
    k.characters.release_death(actor, 99).unwrap();
    k.sync_social_age().unwrap();
    assert_eq!(k.social_player_age(actor), Some(51));
    assert_eq!(k.character(actor).unwrap().revision(), revision + 1);
    k.sync_social_age().unwrap();
    assert_eq!(k.character(actor).unwrap().revision(), revision + 1);
    let binding = bace_gameplay_api::CharacterBinding {
        actor,
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(7),
    };
    let snapshot = k.read_player_snapshot(binding).unwrap();
    assert_eq!(snapshot.chat_age(), Some(51));
    // Restore uses the persisted accepted age, and starts a new explicit tick epoch.
    let mut restored = magic_components_fixture::component_kernel(16);
    restored.social.chat_eligibility.insert(
        actor,
        (
            bace_social::ChatEligibility {
                player_age_seconds: snapshot.chat_age().unwrap(),
                ..Default::default()
            },
            0,
        ),
    );
    restored.tick = 60;
    restored.sync_social_age().unwrap();
    assert_eq!(restored.social_player_age(actor), Some(53));
}

#[test]
fn npc_quest_stamp_keeps_its_revision_while_playtime_accrues() {
    use bace_content::{Emote, EmoteAction};
    use bace_emotes::{NativeLimits, NativeProgram, NativeTrigger};
    use std::sync::Arc;

    let mut k = magic_components_fixture::component_kernel(16);
    let actor = EntityId(1);
    let npc = EntityId(2);
    let binding = bace_gameplay_api::CharacterBinding {
        actor,
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(7),
    };
    k.social.chat_eligibility.insert(
        actor,
        (
            bace_social::ChatEligibility {
                player_age_seconds: 40,
                ..Default::default()
            },
            0,
        ),
    );
    k.configure_npc_services_without_catalogs(
        Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
        1000,
    )
    .unwrap();
    let program = NativeProgram::prepare(
        vec![Emote {
            category: 7,
            probability: 1.0,
            actions: vec![EmoteAction {
                r#type: 22,
                message: Some("AcademeyExitTokenGiven".into()),
                ..Default::default()
            }],
            ..Default::default()
        }],
        NativeLimits::default(),
    )
    .unwrap();
    k.register_native_npc(npc, Arc::new(program), 3.0).unwrap();
    k.start_npc_emote(
        npc,
        Some(actor),
        NativeTrigger {
            category: 7,
            ..Default::default()
        },
        [7; 16],
        1,
        false,
    )
    .unwrap();
    k.step().unwrap();
    let proposal = k.take_npc_proposal().unwrap();
    let crate::NpcEffect::Quest {
        aggregate: Some(fence),
        ..
    } = &proposal.effect
    else {
        panic!("expected a character quest stamp");
    };

    k.tick = 60;
    let snapshot = k
        .read_player_operation_snapshot(
            binding,
            crate::PlayerSnapshotOperation::Npc {
                ticket: proposal.ticket,
            },
            fence.before_revision,
        )
        .unwrap();
    assert_eq!(snapshot.chat_age(), Some(40));
    assert_eq!(
        k.character(actor).unwrap().revision(),
        fence.before_revision
    );
    k.confirm_npc_committed(&proposal).unwrap();
    assert!(k.npc_quest(actor, "AcademeyExitTokenGiven").is_some());
    k.sync_social_age().unwrap();
    assert_eq!(k.social_player_age(actor), Some(42));
    assert_eq!(
        k.character(actor).unwrap().revision(),
        fence.after_revision + 1
    );
}

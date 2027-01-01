use super::*;
use bace_wire::opcode::GameActionType;

#[tokio::test]
async fn enter_pklite_accepts_the_empty_pinned_ace_action_for_the_bound_actor_only() {
    let (_cluster, _directory, mut runtime, key, binding, _) = admitted_binding().await;
    runtime.recalls.bindings.pending.clear();
    // GameActionEnterPkLite.cs at the ACE pin consumes no fields.
    let mut message = use_message(EntityId(2), 71);
    message.bytes = vec![0xb1, 0xf7, 0, 0, 71, 0, 0, 0, 0x8f, 2, 0, 0, 1];
    assert!(matches!(
        runtime.handle_binding_message(key, &message).unwrap(),
        ProgressionIngress::Accepted
    ));
    assert!(runtime.recalls.bindings.pending.is_empty());
    message.bytes.pop();
    assert!(matches!(
        runtime.handle_binding_message(key, &message).unwrap(),
        ProgressionIngress::Accepted
    ));
    let p = &runtime.recalls.bindings.pending[&key];
    assert_eq!(p.kind, BindingKind::PkLite);
    assert_eq!(p.object, binding.actor);
    assert_eq!(p.context.actor, binding.actor);
    assert_eq!(p.context.sequence, 71);
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn approved_pk_lite_action_updates_live_and_saved_status_over_udp() {
    use crate::game_runtime::tests::entered::{fixture, poll_until};
    let mut f = Box::pin(fixture()).await;
    let actor = f.binding.actor.0;
    let start = f.client.messages.len();
    let message = GameActionEnvelope {
        sequence: 1,
        action: GameActionType::EnterPkLite,
        payload: &[],
    }
    .encode(1024)
    .unwrap();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &message);
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        client
            .messages
            .iter()
            .skip(start)
            .any(|m| m.bytes.get(12..20) == Some(&[0x8a, 2, 0, 0, 8, 5, 0, 0]))
            && runtime
                .online_saves
                .baseline(actor)
                .is_some_and(|(saved, ..)| {
                    crate::player_death_state::restore_player_death_state(saved)
                        .is_ok_and(|s| s.pk_status == 64 && s.pk_level == 0)
                })
    })
    .await;
    let row = f
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode(&row.bytes).unwrap();
    assert_eq!(
        crate::player_death_state::restore_player_death_state(&saved)
            .unwrap()
            .pk_status,
        64
    );
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn approved_pk_altar_use_updates_level_and_status_over_udp() {
    use crate::game_runtime::tests::entered::{fixture_with_start_area, poll_until};
    let (records, area, _) = allegiance::relocated_switch(Some(854));
    let mut f = Box::pin(fixture_with_start_area(records, area)).await;
    let actor = f.binding.actor.0;
    let altar = allegiance::SOURCE_STONE;
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        runtime.recalls.bindings.objects.get(&altar) == Some(&BindingKind::PkAltar)
            && client.has_create(altar.0, 0)
    })
    .await;
    let start = f.client.messages.len();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &use_message(altar, 1).bytes);
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        client
            .messages
            .iter()
            .skip(start)
            .any(|m| m.bytes.get(12..20) == Some(&[0xc7, 1, 0, 0, 0, 0, 0, 0]))
            && runtime
                .online_saves
                .baseline(actor)
                .is_some_and(|(saved, ..)| {
                    crate::player_death_state::restore_player_death_state(saved)
                        .is_ok_and(|s| s.pk_status == 4 && s.pk_level == 1)
                })
    })
    .await;
    let row = f
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode(&row.bytes).unwrap();
    let state = crate::player_death_state::restore_player_death_state(&saved).unwrap();
    assert_eq!((state.pk_status, state.pk_level), (4, 1));
}

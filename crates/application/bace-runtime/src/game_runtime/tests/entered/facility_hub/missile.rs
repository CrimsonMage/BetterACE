//! ACE 47edade3 starterGear.json:987–1004 (Aluvian Missile Weapons),
//! EquipMask.cs:34–35 and MotionStance.BowCombat.
use super::*;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};

const EQUIPMENT: [(u32, u32); 2] = [(12741, 0x0040_0000), (31717, 0x0080_0000)];

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn authenticated_facility_hub_returns_to_missile_after_materializing() {
    Box::pin(return_to_stance(4)).await;
}

pub(super) async fn equip(f: &mut EnteredFixture, sequence: u32) -> [u32; 2] {
    let key = f.key;
    let actor = f.binding.actor.0;
    let ids = EQUIPMENT.map(|(template, _)| {
        f.runtime
            .online_saves
            .inventory_baselines(actor)
            .into_iter()
            .find(|i| i.entity.state.weenie_id == template)
            .unwrap_or_else(|| panic!("starter template {template} missing"))
            .entity
            .object_id
    });
    for (i, (id, (_, slot))) in ids.into_iter().zip(EQUIPMENT).enumerate() {
        let from = f.client.messages.len();
        let payload = [id.to_le_bytes(), slot.to_le_bytes()].concat();
        send(f, sequence + i as u32, A::GetAndWieldItem, &payload);
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            poll_until(&mut f.runtime, &mut f.client, |r, c| {
                assert_eq!(r.inventory_failure(key), None);
                assert_eq!(
                    events(c, from, E::InventoryServerSaveFailed).next(),
                    None,
                    "wield slot {slot:#x}"
                );
                !r.inventory_ingress_blocked(key)
                    && events(c, from, E::WieldObject).any(|p| p.starts_with(&payload))
            }),
        )
        .await
        .unwrap_or_else(|_| panic!("missing wield response for slot {slot:#x}"));
    }
    assert_equipped(f, ids).await;
    ids
}

pub(super) async fn assert_equipped(f: &EnteredFixture, ids: [u32; 2]) {
    for (id, (template, slot)) in ids.into_iter().zip(EQUIPMENT) {
        let row = f.runtime.bootstrap.store.load(id).await.unwrap().unwrap();
        let item = ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
        assert_eq!(item.entity.state.weenie_id, template);
        assert!(
            matches!(item.placement, ItemPlacementV2::Contained { container, equipped, .. }
            if container == f.binding.actor.0 && equipped == slot)
        );
        if template == 31717 {
            let count = item
                .entity
                .state
                .properties
                .ints
                .iter()
                .find(|p| p.id == 12)
                .unwrap();
            assert_eq!(count.value, 250);
        }
    }
}

pub(super) async fn reenter(f: &mut EnteredFixture, ids: [u32; 2]) {
    let actor = f.binding.actor;
    let key = f.key;
    let account = f.runtime.sessions[&key].account.name.clone();
    let from = f.client.messages.len();
    f.client
        .send_message(&f.runtime, key, &M::CharacterLogOff.0.to_le_bytes());
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.players.entered(actor)
            && c.messages[from..]
                .iter()
                .any(|m| m.queue == 9 && m.bytes.starts_with(&M::CharacterList.0.to_le_bytes()))
    })
    .await;
    let from = f.client.messages.len();
    let mut enter = bace_wire::Writer::new();
    enter.u32(M::CharacterEnterWorld.0);
    enter.u32(actor.0);
    enter.string16(account.as_str()).unwrap();
    f.client.send_message(&f.runtime, key, &enter.into_bytes());
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        assert!(r.sessions[&key].failure.is_none());
        r.players.entered(actor) && c.has_entry_packets(actor.0, from)
    })
    .await;
    let loading = f.runtime.sessions[&key].loading.as_ref().unwrap();
    assert_eq!(loading.receipt.unwrap().total_logins, 2);
    for (id, (_, slot)) in ids.into_iter().zip(EQUIPMENT) {
        let item = loading
            .loaded
            .inventory
            .iter()
            .find(|i| i.entity.object_id == id)
            .unwrap();
        assert!(
            matches!(item.placement, ItemPlacementV2::Contained { container, equipped, .. }
            if container == actor.0 && equipped == slot)
        );
    }
    send(f, 1, A::LoginComplete, &[]);
    poll_until(&mut f.runtime, &mut f.client, |r, _| {
        r.visibility
            .service
            .test_accepted_view(actor)
            .is_some_and(|v| v.cell == HUB && v.grounded && !v.held)
    })
    .await;
}

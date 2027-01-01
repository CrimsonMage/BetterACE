use super::*;
#[path = "healing/keys.rs"]
mod keys;
#[path = "healing/other.rs"]
mod other;
#[path = "healing/scroll.rs"]
mod scroll;

/// Pinned ACE Healer.HandleActionUseOnTarget/DoHealMotion/DoHealing: a wounded
/// self-target uses SkillHealSelf, then spends one Structure after motion and
/// publishes UseDone only after the player/item durable placement.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn self_healer_use_waits_for_motion_and_durable_charge() {
    let mut fixture = Box::pin(fixture_with_healer()).await;
    let actor = fixture.binding.actor.0;
    let source = fixture.runtime.sessions[&fixture.key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|row| row.entity.state.weenie_id == 12748)
        .expect("private starter healer");
    let kit = source.entity.object_id;
    assert!(fixture.client.has_create(kit, 0));
    assert_eq!(
        source
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|p| p.id == 92)
            .unwrap()
            .value,
        3
    );
    let start = fixture.client.messages.len();
    let mut payload = Vec::new();
    payload.extend_from_slice(&kit.to_le_bytes());
    payload.extend_from_slice(&actor.to_le_bytes());
    let request = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: bace_wire::opcode::GameActionType::UseWithTarget,
        payload: &payload,
    }
    .encode(1024)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, fixture.key, 3, &request);
    let key = fixture.key;
    poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            runtime.healing_kit_failure(key).is_some()
                || client
                    .messages
                    .iter()
                    .skip(start)
                    .any(|m| m.queue == 9 && m.bytes.get(12..16) == Some(&0x01c7u32.to_le_bytes()))
        },
    )
    .await;
    assert_eq!(fixture.runtime.healing_kit_failure(key), None);
    let events = &fixture.client.messages[start..];
    let motion = events
        .iter()
        .position(|m| m.bytes.get(..4) == Some(&0xf74cu32.to_le_bytes()))
        .expect("SkillHealSelf motion");
    let use_done = events
        .iter()
        .position(|m| m.queue == 9 && m.bytes.get(12..16) == Some(&0x01c7u32.to_le_bytes()))
        .expect("committed UseDone");
    assert!(motion < use_done, "motion precedes durable result");
    assert_eq!(
        events[use_done].bytes.get(16..20),
        Some(&0u32.to_le_bytes()[..])
    );
    let stored = fixture
        .runtime
        .bootstrap
        .store
        .load(kit)
        .await
        .unwrap()
        .unwrap();
    let spent = bace_storage_codec::ItemSaveV5::decode_or_migrate(&stored.bytes, None).unwrap();
    assert_eq!(
        spent
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|p| p.id == 92)
            .unwrap()
            .value,
        2
    );
    assert_eq!(
        spent
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|p| p.id == 19)
            .unwrap()
            .value,
        60
    );
    assert!(
        events
            .iter()
            .any(|m| m.bytes.get(5..9) == Some(&kit.to_le_bytes())
                && m.bytes.get(9..13) == Some(&92u32.to_le_bytes()))
    );
    let stored = fixture
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let player = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&stored.bytes).unwrap();
    let props = &player.player.entity.state.properties;
    let skill = props.skills.iter().find(|s| s.id == 21).unwrap();
    assert_eq!(skill.value.resistance_at_last_check, 2);
    assert!(skill.value.last_used_time > 0.0);
    assert!(props.int64s.iter().any(|p| p.id == 1 && p.value >= 2));
    assert!(!fixture.runtime.healing_kits.has_pending());
    fixture.shutdown().await;
}

fn food_record(wcid: u32) -> bace_storage_codec::PackRecord {
    use bace_storage_codec::{PackKey, PackLookup, PackRecord};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 1,
            id: u64::from(wcid),
        })
        .unwrap()
    else {
        panic!("food template")
    };
    let mut w = bace_content_tools::decode(record.bytes()).unwrap();
    // Isolated starter slot. Preserve every authored restorative and motion field.
    w.weenie_id = 12748;
    w.class_name = "fixtureconsumable".into();
    PackRecord {
        key: PackKey {
            namespace: 1,
            id: 12748,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&w).unwrap()),
    }
}

fn low_pools(saved: &mut bace_storage_codec::PlayerSaveV6) {
    let props = &mut saved.player.entity.state.properties;
    for attr in &mut props.secondary_attributes {
        if matches!(attr.id, 3 | 5) {
            attr.value.current_level = 1;
        }
    }
    for id in [3, 4, 5] {
        crate::game_inventory::set(&mut props.floats, id, 0.0);
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn apple_restores_stamina_and_consumes_the_exact_source() {
    use_food(258, 4, 5).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn mana_potion_restores_mana_and_consumes_the_exact_source() {
    use_food(379, 6, 26).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn infusion_applies_spell_and_consumes_the_exact_source() {
    use_food(28833, 0, 1999).await;
}

// One fixture per test process. The approved treasure table installs once.
async fn use_food(wcid: u32, vital: u32, after: u32) {
    let mut fixture = Box::pin(fixture_with_region_preload(
        vec![food_record(wcid)],
        0,
        false,
        false,
        false,
        None,
        None,
        4,
        None,
        Some(low_pools),
    ))
    .await;
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let source = fixture.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|s| s.entity.state.weenie_id == 12748)
        .unwrap();
    let id = source.entity.object_id;
    assert_eq!(source.entity.state.weenie_type, 18);
    let start = fixture.client.messages.len();
    let request = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: bace_wire::opcode::GameActionType::Use,
        payload: &id.to_le_bytes(),
    }
    .encode(1024)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &request);
    tokio::time::timeout(
        std::time::Duration::from_secs(20),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                runtime.healing_kit_failure(key).is_some()
                    || client.messages[start..].iter().any(|m| {
                        m.queue == 9 && m.bytes.get(12..16) == Some(&0x01c7u32.to_le_bytes())
                    })
            },
        ),
    )
    .await
    .unwrap();
    assert_eq!(fixture.runtime.healing_kit_failure(key), None, "{wcid}");
    let messages = &fixture.client.messages[start..];
    let done = messages
        .iter()
        .position(|m| m.queue == 9 && m.bytes.get(12..16) == Some(&0x01c7u32.to_le_bytes()))
        .unwrap();
    assert_eq!(
        messages[done].bytes.get(16..20),
        Some(&0u32.to_le_bytes()[..]),
        "{wcid}"
    );
    if vital != 0 {
        let update = messages
            .iter()
            .position(|m| {
                m.bytes.len() == 13
                    && m.bytes.starts_with(
                        &bace_wire::opcode::GameMessageOpcode::PrivateUpdateAttribute2ndLevel
                            .0
                            .to_le_bytes(),
                    )
                    && m.bytes[5..9] == vital.to_le_bytes()
                    && m.bytes[9..13] == after.to_le_bytes()
            })
            .expect("committed private pool update");
        assert!(update < done);
    }
    let stored = fixture
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let player = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&stored.bytes).unwrap();
    if vital == 0 {
        assert!(
            player
                .enchantments
                .iter()
                .any(|entry| entry.spell_id == after as i32
                    && entry.caster_object_id == id
                    && entry.duration > 0.0)
        );
    } else {
        assert_eq!(
            player
                .player
                .entity
                .state
                .properties
                .secondary_attributes
                .iter()
                .find(|row| row.id == vital - 1)
                .unwrap()
                .value
                .current_level,
            after
        );
    }
    assert!(
        fixture
            .runtime
            .online_saves
            .inventory_baseline(actor, id)
            .is_none()
    );
    fixture.shutdown().await;
}

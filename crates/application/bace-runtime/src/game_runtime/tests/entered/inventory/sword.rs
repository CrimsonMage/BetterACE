use super::*;
use bace_content::WeenieV1;
use bace_emotes::{ItemContinuation as Effect, ItemSpeech};

fn templates() -> (WeenieV1, WeenieV1) {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let load = |id| {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing {id}")
        };
        bace_content_tools::decode(row.bytes()).unwrap()
    };
    (load(6385), load(12748))
}

#[test]
#[ignore = "requires the accepted BACE_WORLD_MANIFEST"]
fn sword_6385_resolves_say_and_goto_draw_boundaries() {
    let (sword, _) = templates();
    let pickup = |draw| {
        ItemSpeech::select(&sword, ItemTrigger::Pickup, draw, 0.)
            .unwrap()
            .say
    };
    assert_eq!(pickup(0.49), "I will serve you well, master!");
    assert_eq!(pickup(0.5), "Put me down, you pervert!");
    for trigger in [ItemTrigger::Drop, ItemTrigger::Wield, ItemTrigger::Unwield] {
        let select = |draw| {
            ItemSpeech::select(&sword, trigger, 0., draw)
                .unwrap()
                .continuation
        };
        assert_eq!(select(0.), Some(Effect::Cast(2150)));
        assert_eq!(select(f64::from(0.33f32)), None);
        assert_eq!(
            select(f64::from(0.66f32)),
            Some(Effect::Direct("rawr!".into()))
        );
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn sword_6385_wield_cast_and_unwield_text_are_receipt_gated() {
    use bace_wire::opcode::GameActionType;
    let (sword, mut wand) = templates();
    // Narrow each branch to a single deterministic result on a private
    // starter item. Keep the real weapon's spell, direct text and Goto.
    let mut sets = sword.properties.emotes;
    sets.retain(|set| {
        matches!(set.category, 25 | 26) || set.category == 32 && set.actions[0].r#type != 34
    });
    for set in &mut sets {
        if set.category == 26 {
            set.actions[1].message = Some("alternate".into());
        }
        if set.category == 32 {
            set.probability = 1.;
            if set.actions[0].r#type == 18 {
                set.quest = Some("alternate".into());
            }
        }
    }
    wand.properties.emotes = sets;
    let record = PackRecord {
        key: PackKey {
            namespace: 1,
            id: 12748,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&wand).unwrap()),
    };
    let mut f = Box::pin(fixture_with_start_area(vec![record], 0)).await;
    let actor = f.binding.actor.0;
    let key = f.key;
    let id = f.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|i| i.entity.state.weenie_id == 12748)
        .unwrap()
        .entity
        .object_id;
    for (action, payload, event, expected) in [
        (
            GameActionType::GetAndWieldItem,
            [id.to_le_bytes(), 0x1000000u32.to_le_bytes()].concat(),
            0x23u32,
            0,
        ),
        (
            GameActionType::PutItemInContainer,
            [id.to_le_bytes(), actor.to_le_bytes(), 0i32.to_le_bytes()].concat(),
            0x22u32,
            1,
        ),
    ] {
        let start = f.client.messages.len();
        let packet = bace_wire::GameActionEnvelope {
            sequence: 4,
            action,
            payload: &payload,
        }
        .encode(1024)
        .unwrap();
        f.client.send_message_on_queue(&f.runtime, key, 3, &packet);
        let direct = |bytes: &[u8]| bytes == b"\xe0\xf7\0\0\x05\0rawr!\0\0\0\0\0";
        tokio::time::timeout(
            std::time::Duration::from_secs(60),
            poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
                runtime.inventory_failure(key).is_some()
                    || client.messages[start..].iter().any(|m| {
                        m.bytes.get(12..16) == Some(&event.to_le_bytes())
                            && m.bytes.get(16..20) == Some(&id.to_le_bytes())
                    }) && client.messages[start..]
                        .iter()
                        .filter(|m| direct(&m.bytes))
                        .count()
                        >= expected
            }),
        )
        .await
        .unwrap();
        assert_eq!(f.runtime.inventory_failure(key), None);
        let messages = &f.client.messages[start..];
        assert_eq!(
            messages.iter().filter(|m| direct(&m.bytes)).count(),
            expected
        );
        assert!(
            !messages
                .iter()
                .any(|m| m.bytes.windows(6).any(|s| s == b"Do ..."))
        );
        let row = f
            .runtime
            .bootstrap
            .store
            .load(actor)
            .await
            .unwrap()
            .unwrap();
        let player = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
        let buffs = player
            .enchantments
            .iter()
            .filter(|e| e.spell_id == 2150 && e.caster_object_id == id && e.duration > 0.)
            .count();
        assert_eq!(buffs, 1);
    }
    f.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn sword_6385_drop_speaks_from_ground_item_and_saves_the_same_cast() {
    use bace_storage_codec::{ItemPlacementV2, ItemSaveV5, PlayerSaveV6};
    let (sword, mut wand) = templates();
    let name = sword.properties.strings.iter().find(|p| p.id == 1).unwrap();
    wand.properties
        .strings
        .iter_mut()
        .find(|p| p.id == 1)
        .unwrap()
        .value = name.value.clone();
    let mut sets = sword.properties.emotes;
    sets.retain(|set| {
        matches!(set.category, 10 | 11) || set.category == 32 && set.actions[0].r#type == 19
    });
    for set in &mut sets {
        if set.category == 32 {
            set.probability = 1.;
        }
    }
    wand.properties.emotes = sets;
    let record = PackRecord {
        key: PackKey {
            namespace: 1,
            id: 12748,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&wand).unwrap()),
    };
    let mut f = Box::pin(fixture_with_start_area(vec![record], 0)).await;
    let key = f.key;
    let actor = f.binding.actor;
    let id = StarterInventory::load(&f.runtime, key).wand;
    let send = |f: &mut EnteredFixture, sequence, action, payload: &[u8]| {
        let bytes = bace_wire::GameActionEnvelope {
            sequence,
            action,
            payload,
        }
        .encode(512)
        .unwrap();
        f.client.send_message_on_queue(&f.runtime, key, 3, &bytes);
    };
    send(&mut f, 1, GameActionType::LoginComplete, &[]);
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        client.has_create(id, 0)
            && runtime
                .visibility
                .service
                .test_accepted_view(actor)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let start = f.client.messages.len();
    send(&mut f, 2, GameActionType::DropItem, &id.to_le_bytes());
    // ACE GameMessageHearSpeech, object id then ChatMessageType.Emote.
    let speech = |bytes: &[u8]| {
        bytes.starts_with(&0x2bbu32.to_le_bytes())
            && bytes.ends_with(&[id.to_le_bytes(), 12u32.to_le_bytes()].concat())
    };
    tokio::time::timeout(
        std::time::Duration::from_secs(35),
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            assert_eq!(runtime.inventory_failure(key), None);
            client.messages[start..].iter().any(|m| speech(&m.bytes))
        }),
    )
    .await
    .unwrap();
    let spoken: Vec<_> = f.client.messages[start..]
        .iter()
        .filter(|m| speech(&m.bytes))
        .collect();
    assert_eq!(spoken.len(), 1);
    let mut expected =
        b"\xbb\x02\0\0\x1c\0Do ... something ... odd ...\0\0\x0f\0EmoteTest Sword\0\0\0".to_vec();
    expected.extend_from_slice(&id.to_le_bytes());
    expected.extend_from_slice(&12u32.to_le_bytes());
    assert_eq!(spoken[0].bytes, expected);
    let store = f.runtime.bootstrap.store.clone();
    let row = store.load(id).await.unwrap().unwrap();
    assert!(matches!(
        ItemSaveV5::decode(&row.bytes).unwrap().placement,
        ItemPlacementV2::World(_)
    ));
    let row = store.load(actor.0).await.unwrap().unwrap();
    let player = PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
    assert_eq!(
        player
            .enchantments
            .iter()
            .filter(|e| e.spell_id == 2150 && e.caster_object_id == id && e.duration > 0.)
            .count(),
        1
    );

    // Pickup uses the same ownership fence but the source has lost its
    // world presence. Neither pickup line may be sent by the player.
    let ready = std::time::Instant::now() + std::time::Duration::from_secs(2);
    poll_until(&mut f.runtime, &mut f.client, |_, _| {
        std::time::Instant::now() >= ready
    })
    .await;
    let payload = [id.to_le_bytes(), actor.0.to_le_bytes(), 0u32.to_le_bytes()].concat();
    send(&mut f, 3, GameActionType::PutItemInContainer, &payload);
    tokio::time::timeout(
        std::time::Duration::from_secs(35),
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            assert_eq!(runtime.inventory_failure(key), None);
            client.messages[start..].iter().any(|m| {
                m.bytes.get(12..16) == Some(&0x22u32.to_le_bytes())
                    && m.bytes.get(16..20) == Some(&id.to_le_bytes())
            })
        }),
    )
    .await
    .unwrap();
    let row = store.load(id).await.unwrap().unwrap();
    assert!(
        matches!(ItemSaveV5::decode(&row.bytes).unwrap().placement, ItemPlacementV2::Contained {container,..} if container==actor.0)
    );
    assert_eq!(
        f.client.messages[start..]
            .iter()
            .filter(|m| speech(&m.bytes))
            .count(),
        1
    );
    assert!(
        !f.client.messages[start..]
            .iter()
            .any(|m| m.bytes.starts_with(&0x2bbu32.to_le_bytes())
                && m.bytes.windows(6).any(|w| w == b"I will" || w == b"Put me"))
    );
    f.shutdown().await;
}

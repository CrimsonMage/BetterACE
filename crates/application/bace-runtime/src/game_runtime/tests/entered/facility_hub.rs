//! Pinned ACE WorldObject_Use.cs:289–337, Gem.cs:52–184,
//! WorldObject_Magic.cs:1315–1348 and accepted spell 5175.
use super::*;
mod missile;
use bace_storage_codec::PlayerSaveV6;
use bace_wire::opcode::{GameActionType as A, GameEventType as E, GameMessageOpcode as M};

const GEM: u32 = 49563;
const HUB: u32 = 0x8a02_0212;
const QUEST: &str = "FaciltyHubFound_1111";

fn seed_level<const LEVEL: i32>(saved: &mut PlayerSaveV6) {
    let p = &mut saved.player.entity.state.properties;
    // Retail portal DAT XpTable.character_level_xp at the two boundary levels.
    let xp = match LEVEL {
        9 => 58895,
        10 => 83511,
        _ => panic!("unsupported fixture level"),
    };
    crate::game_inventory::set(&mut p.ints, 25, LEVEL);
    for id in [1, 2] {
        crate::game_inventory::set(&mut p.int64s, id, xp);
    }
}

fn send(f: &mut EnteredFixture, sequence: u32, action: A, payload: &[u8]) {
    let bytes = bace_wire::GameActionEnvelope {
        sequence,
        action,
        payload,
    }
    .encode(1024)
    .unwrap();
    f.client.send_message_on_queue(&f.runtime, f.key, 3, &bytes);
}

async fn enter<const LEVEL: i32>(weapon_skill: Option<u32>) -> (EnteredFixture, u32) {
    let mut f = Box::pin(fixture_with_starting_weapon(
        vec![],
        0,
        false,
        false,
        weapon_skill,
        Some(GEM),
        None,
        2,
        None,
        Some(seed_level::<LEVEL>),
    ))
    .await;
    let actor = f.binding.actor;
    let id = f
        .runtime
        .online_saves
        .inventory_baselines(actor.0)
        .into_iter()
        .find(|i| i.entity.state.weenie_id == GEM)
        .unwrap()
        .entity
        .object_id;
    send(&mut f, 1, A::LoginComplete, &[]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        c.has_create(id, 0)
            && r.visibility
                .service
                .test_accepted_view(actor)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    (f, id)
}

fn events(c: &client::Client, start: usize, kind: E) -> impl Iterator<Item = &[u8]> {
    c.messages[start..].iter().filter_map(move |m| {
        let e = bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).ok()?;
        (m.queue == 9 && e.event == kind).then_some(e.payload)
    })
}

fn teleports(c: &client::Client, start: usize) -> usize {
    c.messages[start..]
        .iter()
        .filter(|m| m.bytes.starts_with(&M::PlayerTeleport.0.to_le_bytes()))
        .count()
}

async fn activate(f: &mut EnteredFixture, id: u32, seq: u32, denial: Option<&str>) -> usize {
    let start = f.client.messages.len();
    let key = f.key;
    send(f, seq, A::Use, &id.to_le_bytes());
    tokio::time::timeout(
        std::time::Duration::from_secs(50),
        poll_until(&mut f.runtime, &mut f.client, |r, c| {
            assert_eq!(r.recall_failure(key), None);
            assert_eq!(r.portal_failure(), None);
            events(c, start, E::UseDone).next().is_some()
        }),
    )
    .await
    .expect("gem completion");
    assert_eq!(
        events(&f.client, start, E::UseDone).collect::<Vec<_>>(),
        [&[0u8; 4][..]]
    );
    assert_eq!(
        f.runtime
            .online_saves
            .inventory_baseline(f.binding.actor.0, id)
            .unwrap()
            .entity
            .state
            .weenie_id,
        GEM
    );
    let text = events(&f.client, start, E::CommunicationTransientString)
        .next()
        .map(|p| {
            let len = u16::from_le_bytes(p[..2].try_into().unwrap()) as usize;
            std::str::from_utf8(&p[2..2 + len]).unwrap()
        });
    assert_eq!(text, denial);
    assert_eq!(
        events(&f.client, start, E::WeenieError).next(),
        None,
        "unexpected gem failure"
    );
    if denial.is_some() {
        assert_eq!(teleports(&f.client, start), 0);
        assert!(
            events(&f.client, start, E::MagicUpdateEnchantment)
                .next()
                .is_none()
        );
    }
    start
}

async fn saved(f: &EnteredFixture) -> PlayerSaveV6 {
    let row = f
        .runtime
        .bootstrap
        .store
        .load(f.binding.actor.0)
        .await
        .unwrap()
        .unwrap();
    PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap()
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn authenticated_facility_hub_level_nine_keeps_gem_and_position() {
    let (mut f, id) = Box::pin(enter::<9>(None)).await;
    let before = saved(&f).await;
    activate(
        &mut f,
        id,
        2,
        Some("You are not high enough level to use that!"),
    )
    .await;
    let after = saved(&f).await;
    assert_eq!(
        before.player.entity.state.properties.positions,
        after.player.entity.state.properties.positions
    );
    assert!(
        !after
            .player
            .quests
            .iter()
            .any(|q| q.name.eq_ignore_ascii_case(QUEST))
    );
    assert!(!after.enchantments.iter().any(|e| e.spell_id == 0x80dd));
    f.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn authenticated_facility_hub_lands_stamps_and_shares_cooldown() {
    let (mut f, id) = Box::pin(enter::<10>(None)).await;
    let actor = f.binding.actor;
    let start = activate(&mut f, id, 2, None).await;
    let travel = bace_wire::ChatMessage::System {
        text: "You have been teleported.",
        chat_type: 7,
    }
    .encode()
    .unwrap();
    poll_until(&mut f.runtime, &mut f.client, |_, c| {
        teleports(c, start) > 0 && c.messages[start..].iter().any(|m| m.bytes == travel)
    })
    .await;
    assert_eq!(
        events(&f.client, start, E::MagicUpdateEnchantment)
            .filter(|p| p.get(..2) == Some(&0x80ddu16.to_le_bytes()[..])
                && p.get(28..32) == Some(&id.to_le_bytes()[..]))
            .count(),
        1
    );
    // ACE GameMessageScript: actor, script and scale on the object queue.
    // SpellFormula uses 0.4 for a copper scarab. Hide follows the effect.
    let prefix = [0xf755u32.to_le_bytes(), actor.0.to_le_bytes()].concat();
    let scripts = f.client.messages[start..]
        .iter()
        .filter(|m| m.queue == 10 && m.bytes.starts_with(&prefix))
        .map(|m| &m.bytes[8..])
        .collect::<Vec<_>>();
    let effect = [16u32.to_le_bytes(), 0.4f32.to_le_bytes()].concat();
    let hide = [0x74u32.to_le_bytes(), 1f32.to_le_bytes()].concat();
    assert_eq!(
        scripts
            .windows(2)
            .filter(|pair| pair[0] == effect && pair[1] == hide)
            .count(),
        1
    );
    let after = saved(&f).await;
    let pos = &after
        .player
        .entity
        .state
        .properties
        .positions
        .iter()
        .find(|p| p.id == 1)
        .unwrap()
        .value;
    assert_eq!(pos.obj_cell_id, HUB);
    assert!(
        (pos.position_x - 58.6391).abs() < 0.01
            && (pos.position_y + 89.9231).abs() < 0.01
            && (pos.position_z - 6.005).abs() < 0.1,
        "{pos:?}"
    );
    assert!(
        after
            .enchantments
            .iter()
            .any(|e| e.spell_id == 0x80dd && e.caster_object_id == id)
    );
    let stamp = after
        .player
        .quests
        .iter()
        .find(|q| q.name.eq_ignore_ascii_case(QUEST))
        .unwrap();
    assert_eq!(stamp.completions, 1);
    send(&mut f, 3, A::LoginComplete, &[]);
    poll_until(&mut f.runtime, &mut f.client, |r, _| {
        r.visibility
            .service
            .test_accepted_view(actor)
            .is_some_and(|v| v.cell == HUB && v.grounded && !v.held)
    })
    .await;
    assert_eq!(events(&f.client, start, E::UseDone).count(), 1);
    activate(&mut f, id, 4, Some("You have used this item too recently")).await;
    assert_eq!(teleports(&f.client, start), 1);
    assert_eq!(
        saved(&f)
            .await
            .player
            .quests
            .iter()
            .find(|q| q.name.eq_ignore_ascii_case(QUEST)),
        Some(stamp)
    );
    f.shutdown().await;
}

// ACE Player_Use.ApplyConsumable:279–306 returns the player to the
// original stance after the Sanctuary motion and callback.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn authenticated_facility_hub_returns_to_melee_after_materializing() {
    Box::pin(return_to_stance(2)).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn authenticated_facility_hub_returns_to_magic_after_materializing() {
    Box::pin(return_to_stance(8)).await;
}

async fn return_to_stance(original: u32) {
    let (mut f, id) = Box::pin(enter::<10>((original == 4).then_some(47))).await;
    let mut sequence = 2;
    let bow = if original == 4 {
        let equipped = Box::pin(missile::equip(&mut f, sequence)).await;
        sequence += 2;
        Some(equipped)
    } else {
        None
    };
    let actor = f.binding.actor;
    let start = f.client.messages.len();
    let mode = |c: &client::Client, from: usize, value: u32| {
        c.messages[from..].iter().any(|m| {
            m.queue == 9
                && m.bytes.len() == 13
                && m.bytes.starts_with(&0x2cdu32.to_le_bytes())
                && m.bytes[5..9] == 40u32.to_le_bytes()
                && m.bytes[9..] == value.to_le_bytes()
        })
    };
    let ready_style = |r: &GameRuntime| {
        let view = r.visibility.service.test_accepted_view(actor)?;
        let motion = view.motion.as_ref().ok()?.as_ref()?;
        (view.grounded && !view.held && motion.actions.is_empty() && motion.style & 0xffff != 0x3d)
            .then_some(motion.style)
    };
    send(
        &mut f,
        sequence,
        A::ChangeCombatMode,
        &original.to_le_bytes(),
    );
    tokio::time::timeout(
        std::time::Duration::from_secs(20),
        poll_until(&mut f.runtime, &mut f.client, |r, c| {
            mode(c, start, original) && ready_style(r).is_some()
        }),
    )
    .await
    .expect("enter combat before using the gem");
    let style = ready_style(&f.runtime).unwrap();
    if original == 8 {
        assert_eq!(style & 0xffff, 0x49);
    }
    if bow.is_some() {
        assert_eq!(style & 0xffff, 0x3f, "BowCombat with ammunition");
    }
    let from = activate(&mut f, id, sequence + 1, None).await;
    assert!(mode(&f.client, from, 1), "Sanctuary must enter peace");
    assert!(
        !mode(&f.client, from, original),
        "premature combat restoration"
    );
    tokio::time::timeout(
        std::time::Duration::from_secs(20),
        poll_until(&mut f.runtime, &mut f.client, |_, c| teleports(c, from) > 0),
    )
    .await
    .expect("successful gem use must start transit");
    send(&mut f, sequence + 2, A::LoginComplete, &[]);
    tokio::time::timeout(
        std::time::Duration::from_secs(25),
        poll_until(&mut f.runtime, &mut f.client, |r, c| {
            r.visibility
                .service
                .test_accepted_view(actor)
                .is_some_and(|v| v.cell == HUB)
                && ready_style(r) == Some(style)
                && mode(c, from, original)
        }),
    )
    .await
    .unwrap_or_else(|_| {
        panic!(
            "expected style {style:#x} after arrival, got {:?}, mode {original} restored {}",
            f.runtime.visibility.service.test_accepted_view(actor),
            mode(&f.client, from, original)
        )
    });
    assert_eq!(teleports(&f.client, from), 1);
    if let Some(bow) = bow {
        missile::assert_equipped(&f, bow).await;
        Box::pin(missile::reenter(&mut f, bow)).await;
    }
    f.shutdown().await;
}

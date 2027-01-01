use super::super::tests::{adopt, fixture};
use super::*;
use bace_gameplay_api::{CharacterBinding, CharacterUi, DoorChange, SessionId};
use bace_geometry::{Aabb, Vec3};
use bace_types::AccountId;

const DOOR: EntityId = EntityId(400);
const ACTOR: EntityId = EntityId(1);
const KEY: EntityId = EntityId(11);

fn setup(uses: Option<u32>, code: Option<&str>, distance: f32) -> Kernel {
    let mut k = fixture();
    k.commands.clear();
    k.register_character_ui(
        CharacterBinding {
            actor: ACTOR,
            account: AccountId(1),
            session: SessionId(1),
        },
        crate::OwnedUiState {
            state: CharacterUi::default(),
            known_spells: vec![],
            component_templates: vec![],
            entered: true,
        },
    )
    .map_err(|e| e.0)
    .unwrap();
    let mut key = k.inventory.item(EntityId(10)).unwrap().clone();
    key.id = KEY;
    key.template = 600;
    key.structure = uses;
    key.place = ItemPlace::Contained {
        container: ACTOR,
        slot: 1,
        equipped: 0,
    };
    k.register_inventory_item(key).unwrap();
    let (cell, pose) = k.world.actor_state(ACTOR).unwrap();
    let position = pose.position() + Vec3::new(distance, 0., 0.);
    let extent = Vec3::new(0.1, 0.6, 0.5);
    let animation = |ethereal| crate::PreparedDoorAnimation {
        duration_ticks: 2,
        hooks: vec![crate::PreparedDoorHook {
            offset_ticks: 1,
            ethereal,
        }],
    };
    k.register_door(
        DOOR,
        crate::PreparedDoor {
            collider: bace_world::DoorCollider {
                cell,
                position,
                bounds: Aabb::new(position - extent, position + extent).unwrap(),
                solid: true,
            },
            style: 0x003d,
            initially_open: false,
            initially_locked: true,
            lock_code: code.map(Into::into),
            reset_interval_ticks: Some(6),
            use_radius: 3.,
            open: animation(true),
            close: animation(false),
        },
    )
    .unwrap();
    k
}

fn request(sequence: u32, any: bool) -> C {
    C::UseKey {
        correlation: u64::from(sequence),
        context: ActionContext {
            actor: ACTOR,
            account: AccountId(1),
            session: SessionId(1),
            sequence,
        },
        item: KEY,
        item_revision: 1,
        target: DOOR,
        profile: Box::new(PreparedKey {
            pick: None,
            code: (!any).then(|| "dungeonkey1".into()),
            opens_any_lock: any,
            unlimited_use: false,
            max_structure: Some(3),
            template_value: Some(100),
            template_max_structure: Some(3),
            activation: None,
        }),
    }
}

fn propose(k: &mut Kernel, n: u32, any: bool) -> HealingKitTicket {
    k.enqueue(Command::HealingKit(request(n, any))).unwrap();
    k.step().unwrap();
    let D::Proposed(ticket) = k.take_healing_kit_outcome().unwrap().result.unwrap() else {
        panic!("expected a key proposal")
    };
    assert_eq!(ticket.target, ACTOR);
    assert_eq!(ticket.unlock, Some(DOOR));
    assert!(k.doors.holds_unlock(DOOR, ticket.operation));
    assert!(k.doors.lock_state(DOOR).unwrap().locked);
    assert!(!k.doors.can_retire_region(1));
    ticket
}

#[test]
fn key_use_waits_for_exact_receipt_and_reset_relocks_once() {
    let mut k = setup(Some(3), Some("DungeonKey1"), 2.);
    let ticket = propose(&mut k, 1, false);
    assert_eq!(
        k.doors.scripted_state(DOOR, true, k.tick),
        Ok(DoorChange::Busy)
    );
    assert_eq!(k.inventory.item(KEY).unwrap().structure, Some(3));
    let bad = C::Commit {
        correlation: 2,
        operation: ticket.operation,
        receipt: Some(crate::InventoryReceipt {
            operation: ticket.operation,
            revisions: vec![(KEY, 9)],
        }),
    };
    assert_eq!(
        k.apply_healing_kit_command(bad.clone()).result.unwrap_err(),
        E::Receipt
    );
    assert!(k.doors.lock_state(DOOR).unwrap().locked);
    assert_eq!(k.inventory.item(KEY).unwrap().structure, Some(3));
    adopt(&mut k, &ticket);
    assert!(!k.doors.lock_state(DOOR).unwrap().locked);
    assert!(k.world.door(DOOR).unwrap().solid);
    let key = k.inventory.item(KEY).unwrap();
    assert_eq!(
        (key.structure, key.unit_value, key.revision),
        (Some(2), 67, 2)
    );
    assert!(k.apply_healing_kit_command(bad).result.is_err());
    assert!(k.take_door_event().is_none());
    assert!(matches!(
        k.doors.apply(ACTOR, DOOR, &k.world, k.tick),
        Ok(DoorChange::Motion { open: true, .. })
    ));
    for _ in 0..10 {
        k.step().unwrap();
    }
    let resets: Vec<_> = std::iter::from_fn(|| k.take_door_event())
        .filter_map(|e| e.locked)
        .collect();
    assert_eq!(resets, [true]);
    assert!(k.doors.lock_state(DOOR).unwrap().locked);
}

#[test]
fn rejected_rare_key_is_retained_then_consumed_on_exactly_one_unlock() {
    let mut k = setup(Some(1), None, 2.);
    let t = propose(&mut k, 1, true);
    k.apply_healing_kit_command(C::Reject {
        correlation: 21,
        operation: t.operation,
    })
    .result
    .unwrap();
    assert_eq!(k.inventory.item(KEY).unwrap().structure, Some(1));
    assert!(k.doors.lock_state(DOOR).unwrap().locked);
    assert!(k.doors.can_retire_region(1));
    let t = propose(&mut k, 2, true);
    adopt(&mut k, &t);
    assert!(k.inventory.item(KEY).is_none());
    assert!(!k.doors.lock_state(DOOR).unwrap().locked);
}

#[test]
fn stale_distant_or_wrong_keys_cannot_spend_and_an_unlimited_key_stays_unchanged() {
    for (distance, code, error) in [
        (6., "dungeonkey1", KeyUseError::OutOfRange),
        (2., "dungeonkey2", KeyUseError::IncorrectKey),
    ] {
        let mut k = setup(Some(3), Some(code), distance);
        assert_eq!(
            k.apply_healing_kit_command(request(1, false))
                .result
                .unwrap_err(),
            E::Key(error)
        );
        assert!(k.healing_kits.pending.is_empty());
        assert_eq!(k.inventory.item(KEY).unwrap().structure, Some(3));
        let mut stale = request(2, true);
        if let C::UseKey { item_revision, .. } = &mut stale {
            *item_revision = 2;
        }
        assert_eq!(
            k.apply_healing_kit_command(stale).result.unwrap_err(),
            E::Stale
        );
        assert!(k.doors.lock_state(DOOR).unwrap().locked);
    }
    let mut k = setup(None, Some("dungeonkey1"), 2.);
    let before = k.inventory.item(KEY).unwrap().clone();
    let t = propose(&mut k, 1, false);
    assert!(t.inventory.is_none());
    adopt(&mut k, &t);
    assert_eq!(k.inventory.item(KEY), Some(&before));
    assert_eq!(
        k.apply_healing_kit_command(request(2, false))
            .result
            .unwrap_err(),
        E::Key(KeyUseError::AlreadyUnlocked)
    );
}

fn pick(seq: u32, resistance: Option<i32>, additive: i32) -> C {
    let mut command = request(seq, false);
    if let C::UseKey { profile, .. } = &mut command {
        profile.pick = Some(crate::PreparedLockpick {
            resistance,
            additive,
            multiplier: 1.,
        });
    }
    command
}

#[test]
fn lockpick_modifiers_use_percent_for_values_above_one_and_even_rounding() {
    let adjusted = |current, multiplier, additive| {
        effective_skill(
            current,
            crate::PreparedLockpick {
                resistance: Some(25),
                multiplier,
                additive,
            },
        )
    };
    assert_eq!(adjusted(120, 10., -2), Ok(130));
    assert_eq!(adjusted(13, 0.5, 0), Ok(6));
    assert_eq!(adjusted(15, 0.5, 0), Ok(8));
    assert_eq!(adjusted(4, 1., -9), Ok(0));
    assert_eq!(adjusted(100, f64::NAN, 0), Err(E::Content));
}

#[test]
fn absent_resistance_or_training_is_not_a_failed_pick_roll() {
    let mut k = setup(Some(2), None, 1.5);
    for (seq, resistance) in [(1, None), (2, Some(9999))] {
        assert_eq!(
            k.apply_healing_kit_command(pick(seq, resistance, 0))
                .result
                .unwrap_err(),
            E::Key(KeyUseError::CannotLockOrUnlock)
        );
    }
    k.combat.skills.get_mut(&ACTOR).unwrap().values.remove(&23);
    assert_eq!(
        k.apply_healing_kit_command(pick(3, Some(100), 0))
            .result
            .unwrap_err(),
        E::Key(KeyUseError::NotTrained)
    );
    assert!(k.healing_kits.pending.is_empty());
    assert_eq!(k.inventory.item(KEY).unwrap().structure, Some(2));
    assert!(k.doors.lock_state(DOOR).unwrap().locked);
}

#[test]
fn failed_lockpick_spends_one_charge_only_on_commit_and_keeps_lock_closed() {
    let mut k = setup(Some(2), None, 1.5);
    let attempt = |k: &mut Kernel, seq| {
        let D::Proposed(ticket) = k
            .apply_healing_kit_command(pick(seq, Some(9998), 0))
            .result
            .unwrap()
        else {
            panic!()
        };
        assert!(!ticket.success);
        assert!(ticket.proficiency.is_none());
        assert!(k.doors.holds_unlock(DOOR, ticket.operation));
        ticket
    };
    let ticket = attempt(&mut k, 1);
    k.apply_healing_kit_command(C::Reject {
        correlation: 4,
        operation: ticket.operation,
    })
    .result
    .unwrap();
    assert_eq!(k.inventory.item(KEY).unwrap().structure, Some(2));
    let ticket = attempt(&mut k, 2);
    adopt(&mut k, &ticket);
    assert_eq!(k.inventory.item(KEY).unwrap().structure, Some(1));
    assert!(k.doors.lock_state(DOOR).unwrap().locked);
    assert!(!k.doors.holds_unlock(DOOR, ticket.operation));
}

#[test]
fn successful_lockpick_spends_final_charge_and_credits_lockpick_only_once() {
    let mut k = setup(Some(1), None, 1.5);
    super::super::proficiency_tests::enable_progression(&mut k, 0);
    let D::Proposed(ticket) = k
        .apply_healing_kit_command(pick(1, Some(120), 2000))
        .result
        .unwrap()
    else {
        panic!()
    };
    assert!(ticket.success);
    let patch = ticket.proficiency.as_ref().expect("lockpick credit");
    assert_eq!(patch.change.usage.skill, 23);
    assert_eq!(patch.change.usage.difficulty, 120);
    assert_eq!(k.character(ACTOR).unwrap().available_experience(), 0);
    assert!(k.doors.lock_state(DOOR).unwrap().locked);
    adopt(&mut k, &ticket);
    assert_eq!(k.character(ACTOR).unwrap().available_experience(), 132);
    assert!(!k.doors.lock_state(DOOR).unwrap().locked);
    assert!(k.inventory.item(KEY).is_none());
}

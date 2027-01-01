//! ACE 47edade3 Healer.DoHealing and GetHealAmount. The healer pays
//! stamina even when the recipient gets stamina from a rejuvenation kit.
use super::super::tests::{fixture, motion, use_kit_with_boost};
use super::*;
use bace_character::{CharacterProgression, ProgressionTables, RankTable};
use bace_entity::{Actor, Combatant, CombatantProfile, VitalPool};
use bace_gameplay_api::{CharacterUi, SessionId};
use bace_geometry::Vec3;
use bace_motion::Capabilities;
use bace_physics::Body;
use bace_types::AccountId;

const HEALER: EntityId = EntityId(1);
const PATIENT: CharacterBinding = CharacterBinding {
    actor: EntityId(2),
    account: AccountId(2),
    session: SessionId(2),
};

fn pair(distance: f32, healer_pk: u32, patient_pk: u32) -> Kernel {
    let mut k = fixture();
    k.commands.clear();
    let (cell, start) = k.world.actor_state(HEALER).unwrap();
    let body = Body::spawn(
        k.world.scene(cell).unwrap(),
        start.position() + Vec3::new(0., distance, 0.),
        0.5,
        Capabilities {
            speed: 5.,
            jump_impulse: 5.,
        },
    )
    .unwrap();
    k.world
        .insert(Actor {
            id: PATIENT.actor,
            cell,
            body,
        })
        .unwrap();
    let pool = VitalPool {
        maximum: 100,
        current: 30,
    };
    let mut combatant = Combatant::new(CombatantProfile {
        maximum_health: 100,
        melee_damage: 0,
        melee_range: 0.,
        attack_duration: 0.,
        strike_offsets: vec![],
        player: true,
    })
    .unwrap()
    .with_resources(Some(pool), Some(pool))
    .unwrap();
    combatant.set_death_pk_status(patient_pk);
    k.world
        .register_combatant(PATIENT.actor, combatant)
        .unwrap();
    k.world
        .combatant_mut(HEALER)
        .unwrap()
        .set_death_pk_status(healer_pk);
    k.world
        .apply_vital_batch(
            &[VitalMutation {
                actor: PATIENT.actor,
                vital: EntityVital::Health,
                before: 100,
                after: 30,
            }],
            None,
        )
        .unwrap();
    let rank = RankTable::new(&[0, 10]).unwrap();
    k.register_character(
        PATIENT,
        CharacterProgression::new(
            &[],
            Arc::new(ProgressionTables {
                attributes: rank.clone(),
                vitals: rank.clone(),
                trained_skills: rank.clone(),
                specialized_skills: rank,
            }),
            0,
            0,
        )
        .unwrap(),
    )
    .unwrap();
    k.register_character_ui(
        PATIENT,
        crate::OwnedUiState {
            state: CharacterUi::default(),
            known_spells: vec![],
            component_templates: vec![],
            entered: true,
        },
    )
    .map_err(|e| e.0)
    .unwrap();
    k.register_magic_registry(
        PATIENT.actor,
        bace_magic::EnchantmentRegistry::new(128).unwrap(),
        true,
    )
    .unwrap();
    k.register_magic_damage_profile(PATIENT.actor, bace_magic::MagicDamageProfile::neutral(true))
        .unwrap();
    k
}

fn use_other(vital: EntityVital, patient: CharacterBinding) -> Command {
    let mut command = use_kit_with_boost(10_000);
    let Command::HealingKit(C::Use {
        target,
        profile,
        patient: captured,
        motion: chain,
        ..
    }) = &mut command
    else {
        unreachable!()
    };
    *target = patient.actor;
    *captured = Some(patient);
    *chain = motion(0x1000_010f);
    profile.vital = Some(vital);
    command
}

fn proposal(k: &mut Kernel, vital: EntityVital, approach: bool) -> HealingKitTicket {
    k.enqueue(use_other(vital, PATIENT)).unwrap();
    let mut started = false;
    let mut moved = false;
    for _ in 0..120 {
        k.step().unwrap();
        while let Some(out) = k.take_healing_kit_outcome() {
            match out.result.unwrap() {
                D::Approaching => moved = true,
                D::MotionStarted { command, .. } => {
                    assert_eq!(command, 0x1000_010f);
                    started = true;
                }
                D::Proposed(t) => {
                    assert!(started);
                    assert_eq!(moved, approach);
                    assert!(t.success);
                    assert_eq!(t.patient.map(|(p, _)| p), Some(PATIENT));
                    return t;
                }
                _ => panic!("unexpected decision"),
            }
        }
    }
    panic!("proposal timed out")
}

fn commit(t: &HealingKitTicket, revision: u64) -> C {
    C::Commit {
        correlation: 11,
        operation: t.operation,
        receipt: Some(crate::InventoryReceipt {
            operation: t.operation,
            revisions: vec![(EntityId(10), revision)],
        }),
    }
}

#[test]
fn other_player_kit_keeps_stamina_debit_and_all_three_target_pools_distinct() {
    for vital in [EntityVital::Health, EntityVital::Stamina, EntityVital::Mana] {
        let mut k = pair(1.2, 4, 2);
        let ticket = proposal(&mut k, vital, false);
        assert_eq!(ticket.vitals.len(), 2);
        assert!(ticket.stamina_cost > 0);
        assert_eq!(k.world.vital(PATIENT.actor, vital).unwrap().current, 30);
        assert_eq!(
            k.world.vital(HEALER, EntityVital::Stamina).unwrap().current,
            100
        );
        assert!(k.characters.reserved(PATIENT.actor));
        assert!(k.characters.reserved(HEALER));
        assert!(matches!(
            k.apply_healing_kit_command(commit(&ticket, 99)).result,
            Err(E::Receipt)
        ));
        assert_eq!(k.world.vital(PATIENT.actor, vital).unwrap().current, 30);
        assert!(matches!(
            k.apply_healing_kit_command(commit(&ticket, 2)).result,
            Ok(D::Committed(_))
        ));
        assert!(
            k.apply_healing_kit_command(commit(&ticket, 2))
                .result
                .is_err()
        );
        assert_eq!(
            k.world.vital(PATIENT.actor, vital).unwrap().current,
            30 + ticket.heal_amount
        );
        assert_eq!(
            k.world.vital(HEALER, EntityVital::Stamina).unwrap().current,
            100 - ticket.stamina_cost
        );
        assert_eq!(
            k.world.vital(HEALER, EntityVital::Health).unwrap().current,
            40
        );
        assert_eq!(k.inventory.item(EntityId(10)).unwrap().structure, Some(2));
        assert!(!k.characters.reserved(PATIENT.actor));
        assert!(!k.characters.reserved(HEALER));
    }
}

#[test]
fn approach_rechecks_distance_and_rollback_releases_both_characters() {
    let mut k = pair(5., 0x40, 0x40);
    let t = proposal(&mut k, EntityVital::Health, true);
    assert_eq!(
        k.healing_approach_radius(HEALER, PATIENT.actor).unwrap(),
        None
    );
    k.apply_healing_kit_command(C::Reject {
        correlation: 10,
        operation: t.operation,
    })
    .result
    .unwrap();
    assert_eq!(k.inventory.item(EntityId(10)).unwrap().structure, Some(3));
    assert_eq!(
        k.world
            .vital(PATIENT.actor, EntityVital::Health)
            .unwrap()
            .current,
        30
    );
    assert_eq!(
        k.world.vital(HEALER, EntityVital::Stamina).unwrap().current,
        100
    );
    assert!(!k.characters.reserved(PATIENT.actor));
    assert!(!k.characters.reserved(HEALER));
}

#[test]
fn stale_session_and_incompatible_pk_cannot_start_or_finish_a_heal() {
    for (pk, patient, error) in [
        (0x40, PATIENT, E::DifferentPk),
        (
            4,
            CharacterBinding {
                session: SessionId(3),
                ..PATIENT
            },
            E::UnsupportedTarget,
        ),
    ] {
        let mut k = pair(1.2, 4, pk);
        k.enqueue(use_other(EntityVital::Mana, patient)).unwrap();
        k.step().unwrap();
        assert_eq!(
            k.take_healing_kit_outcome().unwrap().result.unwrap_err(),
            error
        );
        assert!(k.healing_kits.animations.is_empty());
        assert_eq!(k.inventory.item(EntityId(10)).unwrap().structure, Some(3));
    }
    let mut k = pair(1.2, 2, 2);
    k.enqueue(use_other(EntityVital::Mana, PATIENT)).unwrap();
    k.step().unwrap();
    assert!(matches!(
        k.take_healing_kit_outcome().unwrap().result,
        Ok(D::MotionStarted { .. })
    ));
    k.world
        .combatant_mut(PATIENT.actor)
        .unwrap()
        .set_death_pk_status(4);
    for _ in 0..30 {
        k.step().unwrap();
    }
    assert_eq!(
        k.take_healing_kit_outcome().unwrap().result.unwrap_err(),
        E::DifferentPk
    );
    assert_eq!(k.inventory.item(EntityId(10)).unwrap().structure, Some(3));
    assert!(k.healing_kits.pending.is_empty());
}

#[test]
fn magic_mode_shortens_the_approach_radius_to_allow_for_crouching() {
    let mut k = pair(4., 2, 2);
    assert_eq!(
        k.healing_approach_radius(HEALER, PATIENT.actor).unwrap(),
        Some(0.6)
    );
    k.world.combatant_mut(HEALER).unwrap().set_mode(8);
    assert_eq!(
        k.healing_approach_radius(HEALER, PATIENT.actor).unwrap(),
        Some(0.4)
    );
}

#[test]
fn patient_leaving_reach_during_the_motion_does_not_spend_a_charge() {
    let mut k = pair(1.2, 2, 2);
    k.enqueue(use_other(EntityVital::Health, PATIENT)).unwrap();
    k.step().unwrap();
    assert!(matches!(
        k.take_healing_kit_outcome().unwrap().result,
        Ok(D::MotionStarted { .. })
    ));
    let (cell, pose) = k.world.actor_state(HEALER).unwrap();
    k.world
        .teleport(PATIENT.actor, cell, pose.position() + Vec3::new(0., 5., 0.))
        .unwrap();
    for _ in 0..30 {
        k.step().unwrap();
    }
    assert_eq!(
        k.take_healing_kit_outcome().unwrap().result.unwrap_err(),
        E::MotionDisrupted
    );
    assert!(k.healing_kits.pending.is_empty());
    assert_eq!(k.inventory.item(EntityId(10)).unwrap().structure, Some(3));
    assert_eq!(
        k.world
            .vital(PATIENT.actor, EntityVital::Health)
            .unwrap()
            .current,
        30
    );
    assert_eq!(
        k.world.vital(HEALER, EntityVital::Stamina).unwrap().current,
        100
    );
}

// Pinned ACE Healer.DoHealing spends the charge before the skill roll,
// removes an exhausted kit and leaves UnlimitedUse kits unchanged.
#[test]
fn final_and_eternal_charges_apply_to_self_and_other_even_on_failed_rolls() {
    use super::super::tests::{adopt, proposed_use};
    for other in [false, true] {
        for success in [false, true] {
            for uses in [1, 3, u32::MAX] {
                let mut k = pair(1.2, 2, 2);
                let spare = k.inventory.item(EntityId(10)).unwrap().clone();
                let mut source = spare.clone();
                source.id = EntityId(11);
                source.structure = Some(uses);
                source.place = ItemPlace::Contained {
                    container: HEALER,
                    slot: 1,
                    equipped: 0,
                };
                k.register_inventory_item(source.clone()).unwrap();
                let mut request = if other {
                    use_other(EntityVital::Health, PATIENT)
                } else {
                    use_kit_with_boost(10_000)
                };
                let Command::HealingKit(C::Use { item, profile, .. }) = &mut request else {
                    unreachable!()
                };
                *item = source.id;
                profile.unlimited_use = uses == u32::MAX;
                if !success {
                    profile.boost_value = -10_000;
                }
                let ticket = proposed_use(&mut k, request);
                assert_eq!(ticket.success, success);
                assert_eq!(ticket.inventory.is_none(), uses == u32::MAX);
                assert_eq!(k.inventory.item(source.id), Some(&source));
                assert!(k.inventory.reserved(source.id));
                adopt(&mut k, &ticket);
                assert!(!k.inventory.reserved(source.id));
                assert_eq!(k.inventory.item(spare.id), Some(&spare));
                match uses {
                    1 => assert!(k.inventory.item(source.id).is_none()),
                    3 => {
                        let after = k.inventory.item(source.id).unwrap();
                        assert_eq!(
                            (after.structure, after.unit_value, after.stack),
                            (Some(2), 67, 1)
                        );
                    }
                    _ => assert_eq!(k.inventory.item(source.id), Some(&source)),
                }
            }
        }
    }
}

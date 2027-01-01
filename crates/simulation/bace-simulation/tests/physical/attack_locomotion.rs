//! Retail da50a013 ClientCombatSystem.cpp:1235-1250 requires a Ready missile
//! stance. Manual translation also interrupts melee in BetterACE. Verify the
//! two input orders and both sides of the irreversible launch boundary.
use super::*;
use bace_gameplay_api::CombatRejection;
use bace_simulation::PhysicalCombatEvent as Event;

fn movement(sequence: u32) -> Command {
    Command::Movement {
        actor: EntityId(1),
        epoch: 0,
        sequence,
        intent: bace_motion::MotionIntent::new(Vec3::new(0., 1., 0.), false).unwrap(),
    }
}

fn begin(missile: bool) -> (Kernel, Command) {
    if missile {
        (
            missile_kernel(),
            combat(
                3,
                CombatRequest::TargetedMissile {
                    target: EntityId(2),
                    height: 2,
                    accuracy: 0.5,
                },
            ),
        )
    } else {
        (connected(1.5), attack(2))
    }
}

#[test]
fn movement_first_blocks_attack_and_attack_first_yields_to_movement() {
    for missile in [false, true] {
        for move_first in [false, true] {
            let (mut k, request) = begin(missile);
            if move_first {
                k.enqueue(movement(1)).unwrap();
            }
            k.enqueue(request).unwrap();
            if !move_first {
                k.enqueue(movement(1)).unwrap();
            }
            assert!(k.step().unwrap().is_empty());
            let outcome = k.take_combat_outcome().unwrap().result;
            if move_first {
                assert_eq!(outcome, Err(CombatRejection::Busy));
            } else {
                assert!(outcome.is_ok());
            }
            let mut cancelled = 0;
            for _ in 0..45 {
                for event in drain(&mut k) {
                    match event {
                        Event::AttackCancelled { .. } => cancelled += 1,
                        Event::Motion { .. } | Event::Impact { .. } | Event::Fault { .. } => {
                            panic!("{event:?}")
                        }
                        _ => {}
                    }
                }
                assert!(k.take_physical_launch().is_none());
                k.step().unwrap();
            }
            assert_eq!(cancelled, usize::from(!move_first));
            assert!(k.world().body(EntityId(1)).unwrap().accepted().position().y > 0.1);
            assert_eq!(k.world().combatant(EntityId(2)).unwrap().health(), 1000);
        }
    }
}

#[test]
fn fresh_translation_stops_windup_before_damage_or_ammunition_submission() {
    for missile in [false, true] {
        let (mut k, request) = begin(missile);
        k.enqueue(request).unwrap();
        k.step().unwrap();
        assert!(k.take_combat_outcome().unwrap().result.is_ok());
        assert!(
            k.world()
                .source_motion_token(EntityId(1))
                .is_some_and(|token| token.domain == bace_motion::MotionDomain::Physical)
        );
        drain(&mut k);
        k.enqueue(movement(1)).unwrap();
        let mut cancelled = 0;
        for _ in 0..45 {
            k.step().unwrap();
            cancelled += drain(&mut k)
                .iter()
                .filter(|event| matches!(event, Event::AttackCancelled { .. }))
                .count();
            assert!(k.take_physical_launch().is_none());
        }
        assert_eq!(cancelled, 1);
        assert_eq!(k.world().combatant(EntityId(2)).unwrap().health(), 1000);
        assert!(k.world().body(EntityId(1)).unwrap().accepted().position().y > 0.1);
    }
}

#[test]
fn submitted_launch_fences_movement_until_receipt_then_projectile_survives() {
    let (mut k, request) = begin(true);
    k.enqueue(request).unwrap();
    let flight = (0..30)
        .find_map(|_| {
            k.step().unwrap();
            drain(&mut k);
            k.take_physical_launch()
        })
        .expect("trusted missile release");
    k.enqueue(movement(1)).unwrap();
    assert!(!k.step().unwrap().is_empty());
    assert!(
        !k.world()
            .body(EntityId(1))
            .unwrap()
            .has_manual_translation()
    );
    assert!(
        !drain(&mut k)
            .iter()
            .any(|e| matches!(e, Event::AttackCancelled { .. }))
    );
    receipt(&mut k, &flight);
    k.enqueue(movement(1)).unwrap();
    assert!(k.step().unwrap().is_empty());
    assert!(
        k.world()
            .body(EntityId(1))
            .unwrap()
            .has_manual_translation()
    );
    for _ in 0..30 {
        k.step().unwrap();
        drain(&mut k);
        assert!(k.take_physical_launch().is_none());
    }
    assert!(k.world().combatant(EntityId(2)).unwrap().health() < 1000);
}

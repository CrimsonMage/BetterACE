//! ClientCombatSystem.cpp:1314,1888 at retail da50a013 sends target,
//! height and power, including power changes during repeat. ACE 47edade3
//! Player_Melee.cs:92-141,442 starts each new loop on the primary hand.
use super::*;
use bace_simulation::PhysicalCombatEvent as Event;
const MAIN: u32 = 0x1000_0063;
const OFF: u32 = 0x1000_0187;

pub(super) fn equipped() -> Kernel {
    let mut k = connected(1.5);

    let mut p = prepared(true);
    p.style = 0x80000046;
    p.maneuvers[0].style = p.style;
    let mut off = p.main.clone().unwrap();
    off.entity = 102;
    off.damage_type = 4;
    p.offhand = Some(off);
    p.equipment.push(PhysicalEquipmentStamp {
        entity: 102,
        revision: 1,
        location: 0x200000,
    });
    p.skills.push((
        49,
        PhysicalSkill {
            advancement: 2,
            base: 200,
            current: 200,
        },
    ));
    let mut maneuver = p.maneuvers[0].clone();
    maneuver.motion = 0x10000187;
    maneuver.attack_type = 0x400;
    p.maneuvers.push(maneuver);
    gear(&mut k, 1, 102, 1, 0x200000, 1);
    k.register_physical_combat(EntityId(1), Arc::new(p.clone()))
        .unwrap();
    for offhand in [false, true] {
        let selected = bace_combat::physical::select_melee(&p, 2, 0.5, offhand).unwrap();
        let motion = p.maneuvers[selected.maneuver].motion;
        k.register_physical_motion(
            EntityId(1),
            motion,
            selected.speed,
            chain_in_style(motion, selected.speed, 16, 9, p.style),
        )
        .unwrap();
    }

    k
}

fn until(k: &mut Kernel, mut stop: impl FnMut(Event) -> bool) {
    for _ in 0..180 {
        k.step().unwrap();
        let mut done = false;
        for event in drain(k) {
            assert!(!matches!(event, Event::Fault { .. }), "{event:?}");
            done |= stop(event);
        }
        if done {
            return;
        }
    }
    panic!("no combat event within 180 simulation steps");
}

#[test]
fn independent_attacks_and_cancel_during_refill_start_main_hand() {
    for repeat in [false, true] {
        let mut k = equipped();
        if repeat {
            k.set_physical_options(EntityId(1), 2, 0).unwrap();
        }
        k.enqueue(attack(2)).unwrap();
        let mut starts = vec![];
        until(&mut k, |event| {
            if let Event::Motion { motion, .. } = event {
                starts.push(motion);
            }
            matches!(event, Event::AttackDone { .. })
        });
        if repeat {
            k.enqueue(combat(3, CombatRequest::CancelAttack)).unwrap();
            k.step().unwrap();
            drain(&mut k);
        }
        k.enqueue(attack(4)).unwrap();
        starts.push(next_motion(&mut k));
        assert_eq!(starts, [MAIN, MAIN], "repeat={repeat}");
    }
}

#[test]
fn repeat_uses_the_selected_weapon_through_power_adjustments_and_hooks() {
    let mut k = equipped();
    k.set_physical_options(EntityId(1), 2, 0).unwrap();
    k.enqueue(attack(2)).unwrap();
    let mut motions = vec![];
    let mut impacts = vec![];
    for strike in 0..4 {
        until(&mut k, |event| {
            match event {
                Event::Motion { motion, .. } => motions.push(motion),
                Event::Impact { impact, .. } => {
                    assert!(!impact.evaded);
                    impacts.push(impact.damage_type);
                }
                Event::AttackDone { .. } => return true,
                _ => {}
            }
            false
        });
        if strike == 0 {
            // The retail client can submit another targeted attack when the
            // UI power changed during the automatic refill.
            for (sequence, power) in [(3, 0.65), (4, 0.75)] {
                k.enqueue(combat(
                    sequence,
                    CombatRequest::TargetedMelee {
                        target: EntityId(2),
                        height: 2,
                        power,
                    },
                ))
                .unwrap();
            }
        }
    }
    assert_eq!(motions, [MAIN, OFF, MAIN, OFF]);
    assert_eq!(impacts, [1, 4, 1, 4]);
}

fn next_motion(k: &mut Kernel) -> u32 {
    let mut result = None;
    until(k, |event| {
        if let Event::Motion { motion, .. } = event {
            assert!(result.replace(motion).is_none());
        }
        result.is_some()
    });
    result.unwrap()
}

#[test]
fn manual_replacements_during_a_swing_do_not_consume_extra_hands() {
    let mut k = equipped();
    k.enqueue(attack(2)).unwrap();
    assert_eq!(next_motion(&mut k), MAIN);
    for sequence in 3..10 {
        k.enqueue(attack(sequence)).unwrap();
    }
    assert_eq!(next_motion(&mut k), OFF);
    k.enqueue(combat(10, CombatRequest::CancelAttack)).unwrap();
    k.step().unwrap();
    drain(&mut k);
    k.enqueue(attack(11)).unwrap();
    assert_eq!(next_motion(&mut k), MAIN);
}

#[test]
fn power_adjustment_during_auto_repeat_preserves_the_admitted_refill() {
    let mut k = equipped();
    k.set_physical_options(EntityId(1), 2, 0).unwrap();
    k.enqueue(attack(2)).unwrap();
    until(&mut k, |event| matches!(event, Event::AttackDone { .. }));
    let done = k.ticks();
    k.enqueue(combat(
        3,
        CombatRequest::TargetedMelee {
            target: EntityId(2),
            height: 2,
            power: 0.3,
        },
    ))
    .unwrap();
    assert_eq!(next_motion(&mut k), OFF);
    // Player_Melee.cs:366-384 schedules 0.5 * 0.8s at AttackDone.
    assert!(
        (12..=13).contains(&(k.ticks() - done)),
        "refill took {} ticks",
        k.ticks() - done
    );
}

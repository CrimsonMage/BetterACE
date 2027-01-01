//! Pinned Creature_Combat.GetShieldMod. The attacker stands west of the
//! defender. Only the accepted heading and combat mode change between hits.
use super::*;
use std::f32::consts::{FRAC_PI_2, PI};

fn first_hook(mode: u32, heading: f32) -> u32 {
    let k = kernel_with_world(16, 4, 16, |world| {
        world
            .body_mut(EntityId(2))
            .unwrap()
            .server_heading(heading)
            .unwrap();
        world.combatant_mut(EntityId(2)).unwrap().set_mode(mode);
    });
    let mut target = prepared(false);
    target.main = None;
    target.equipment[0].location = 0x200000;
    target.shield_skill = PhysicalSkill {
        advancement: 3,
        base: 250,
        current: 250,
    };
    target.shield = Some(PhysicalArmorLayer {
        armor: quality(150.),
        modifiers: [quality(1.); 8],
        clothing: false,
        coverage: 0,
        shield: true,
    });
    let mut k = native_with_target(k, target);
    k.enqueue(combat(1, CombatRequest::ChangeMode(2))).unwrap();
    k.step().unwrap();
    k.take_combat_outcome();
    k.enqueue(attack(2)).unwrap();
    for _ in 0..5 {
        k.step().unwrap();
        while let Some(event) = k.take_physical_combat_event() {
            if let bace_simulation::PhysicalCombatEvent::Impact { impact, .. } = event {
                assert!(!impact.evaded);
                return impact.damage;
            }
        }
    }
    panic!("missing melee contact")
}

#[test]
fn accepted_heading_and_mode_gate_shield_at_the_melee_hook() {
    let blocked = first_hook(2, FRAC_PI_2);
    let rear = first_hook(2, -FRAC_PI_2);
    assert!(blocked < rear);
    assert_eq!(first_hook(1, FRAC_PI_2), rear);
    assert_eq!(first_hook(2, 0.), blocked);
    assert_eq!(first_hook(2, PI), blocked);
}

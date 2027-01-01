use super::*;
use bace_geometry::Aabb;
use bace_physics::SyntheticScene;

const CELL: CellId = CellId(0x1234_0001);
const MONSTER: EntityId = EntityId(10);
const ATTACKER: EntityId = EntityId(20);
const BYSTANDER: EntityId = EntityId(21);

fn profile(player: bool) -> CombatantProfile {
    CombatantProfile {
        maximum_health: 100,
        melee_damage: 5,
        melee_range: 3.0,
        attack_duration: 0.1,
        strike_offsets: vec![0.05],
        player,
    }
}

fn encounter(tolerance: u32) -> (World, Population) {
    let mut world = World::default();
    world
        .register_scene(
            CELL,
            SyntheticScene::new(
                0.0,
                Aabb::new(Vec3::new(0.0, 0.0, -1.0), Vec3::new(45.0, 24.0, 6.0)).unwrap(),
                vec![],
            )
            .unwrap(),
        )
        .unwrap();
    let capabilities = Capabilities {
        speed: 1.0,
        jump_impulse: 0.0,
    };
    for (id, x) in [(ATTACKER, 12.0), (BYSTANDER, 11.0)] {
        let body = Body::spawn(
            world.scene(CELL).unwrap(),
            Vec3::new(x, 10.0, 0.5),
            0.5,
            capabilities,
        )
        .unwrap();
        world
            .insert(Actor {
                id,
                cell: CELL,
                body,
            })
            .unwrap();
        world
            .register_combatant(id, Combatant::new(profile(true)).unwrap())
            .unwrap();
    }
    let mut population = Population::new(8);
    population
        .spawn(
            MONSTER,
            NpcBlueprint {
                cell: CELL,
                position: Vec3::new(10.0, 10.0, 0.5),
                radius: 0.5,
                capabilities,
                combat: profile(false),
                visual_range: 5.0,
                think_interval: 1,
                corpse_template: 10,
                xp_override: None,
                loot: vec![],
                death_animation_ticks: 1,
                respawn_ticks: 1,
                corpse_decay_ticks: 10,
            },
            &mut world,
            0,
        )
        .unwrap();
    population.npcs.get_mut(&MONSTER).unwrap().tolerance = tolerance;
    (world, population)
}

#[test]
fn academy_retaliate_tolerance_waits_for_impact_and_attacks_the_exact_player() {
    // Authored Academy Sparring Golem 12698 and Carpenter Wasp 12704 both
    // use Tolerance 0x40, GDLE MonsterAI.h TolerateUnlessAttacked.
    let (mut world, mut population) = encounter(64);
    let mut combat = Combat::new(8);
    let mut inventory = crate::inventory::Inventory::new(8);
    let mut characters = Characters::new(8);
    population.think(&mut world, &mut combat, 0, |_| false);
    assert!(population.melee_candidates.is_empty());

    combat
        .apply(&mut world, ATTACKER, CombatRequest::ChangeMode(2), 0.0)
        .unwrap();
    combat
        .apply(
            &mut world,
            ATTACKER,
            CombatRequest::TargetedMelee {
                target: MONSTER,
                height: 2,
                power: 0.5,
            },
            0.0,
        )
        .unwrap();
    combat.step_with_equipment(&mut world, 0.06, &mut inventory, &characters);
    let impact = combat.take_event().unwrap();
    assert!(matches!(
        impact,
        CombatEvent::Damage {
            attacker: Some(ATTACKER),
            target: MONSTER,
            amount: 5,
            ..
        }
    ));
    assert!(
        population.ingest(impact, &world, &mut characters, 2, (false, false), |_| {
            false
        })
    );
    population.think(&mut world, &mut combat, 2, |_| false);
    assert_eq!(population.melee_candidates, [(MONSTER, ATTACKER)]);
    population.start_melee_candidates(&mut world, &mut combat, &inventory, 2, |_| false);
    combat.step_with_equipment(&mut world, 0.14, &mut inventory, &characters);
    assert_eq!(world.combatant(ATTACKER).unwrap().health(), 95);
    assert_eq!(world.combatant(BYSTANDER).unwrap().health(), 100);

    world.remove(ATTACKER);
    population.think(&mut world, &mut combat, 4, |_| false);
    assert!(population.melee_candidates.is_empty());
    assert_eq!(population.npcs[&MONSTER].target, None);
    assert!(!population.npcs[&MONSTER].awake);
}

#[test]
fn evade_provokes_but_stale_and_no_attack_targets_stay_idle() {
    for (tolerance, current_incarnation, expected) in [
        (64, false, None),
        (1, true, None),
        (64, true, Some(ATTACKER)),
    ] {
        let (world, mut population) = encounter(tolerance);
        let incarnation = world.combatant(MONSTER).unwrap().incarnation();
        population.ingest_retaliation(
            CombatEvent::Damage {
                target_incarnation: if current_incarnation {
                    incarnation
                } else {
                    incarnation.wrapping_add(1)
                },
                attacker: Some(ATTACKER),
                death_blow: None,
                target: MONSTER,
                amount: 0,
                current: 100,
                maximum: 100,
                killed: false,
                revision: 0,
            },
            &world,
            1,
        );
        assert_eq!(population.npcs[&MONSTER].target, expected);
    }
}

#[test]
fn queued_damage_cannot_cross_nonplayer_admissions_at_the_same_alias() {
    let (mut world, mut population) = encounter(64);
    let first = world.combatant(MONSTER).unwrap().incarnation();
    assert!(bace_types::ObjectGuid(first).is_transient());
    let event = CombatEvent::Damage {
        target_incarnation: first,
        attacker: Some(ATTACKER),
        death_blow: None,
        target: MONSTER,
        amount: 100,
        current: 0,
        maximum: 100,
        killed: true,
        revision: 1,
    };
    assert!(!event.stale_damage(&world));
    let blueprint = population.npcs.remove(&MONSTER).unwrap().blueprint;
    world.remove(MONSTER).unwrap();
    assert!(event.stale_damage(&world));
    population.spawn(MONSTER, blueprint, &mut world, 2).unwrap();
    assert_ne!(world.combatant(MONSTER).unwrap().incarnation(), first);
    assert!(event.stale_damage(&world));
    assert_eq!(world.combatant(MONSTER).unwrap().health(), 100);
}

#[test]
fn gdle_tactic_switch_uses_level_distance_or_damage_only_for_eligible_targets() {
    for (choice, expected) in [
        (0x10, ATTACKER),
        (0x20, BYSTANDER),
        (0x40, BYSTANDER),
        (1, ATTACKER),
        (15, ATTACKER),
    ] {
        let (mut world, mut population) = encounter(0);
        population.npcs.get_mut(&MONSTER).unwrap().tactics.choice = choice;
        world
            .combatant_mut(MONSTER)
            .unwrap()
            .damage_from(ATTACKER, 25)
            .unwrap();
        world
            .combatant_mut(MONSTER)
            .unwrap()
            .damage_from(BYSTANDER, 1)
            .unwrap();
        let mut combat = Combat::new(8);
        let profiles = |id| (false, Some(if id == ATTACKER { 1 } else { 275 }));
        population.think_with_targets(&mut world, &mut combat, 1, |_| false, profiles);
        assert_eq!(population.npcs[&MONSTER].target, Some(expected), "{choice}");
        world.combatant_mut(expected).unwrap().damage(100).unwrap();
        population.think_with_targets(&mut world, &mut combat, 2, |_| false, profiles);
        assert_eq!(
            population.npcs[&MONSTER].target,
            Some(if expected == ATTACKER {
                BYSTANDER
            } else {
                ATTACKER
            })
        );
    }
}

#[test]
fn combat_pet_is_a_candidate_and_provoker_but_ordinary_nonplayers_are_not() {
    let (mut world, mut population) = encounter(0);
    let actor = world.remove(BYSTANDER).unwrap();
    world.insert(actor).unwrap();
    world
        .register_combatant(BYSTANDER, Combatant::new(profile(false)).unwrap())
        .unwrap();
    let mut combat = Combat::new(8);
    population.think(&mut world, &mut combat, 0, |_| false);
    assert_eq!(population.npcs[&MONSTER].target, Some(ATTACKER));
    world.combatant_mut(ATTACKER).unwrap().damage(100).unwrap();
    population.think_with_targets(
        &mut world,
        &mut combat,
        1,
        |_| false,
        |id| (id == BYSTANDER, None),
    );
    assert_eq!(population.npcs[&MONSTER].target, Some(BYSTANDER));
    let npc = population.npcs.get_mut(&MONSTER).unwrap();
    npc.target = None;
    npc.tolerance = 64;
    npc.awake = false;
    let impact = CombatEvent::Damage {
        attacker: Some(BYSTANDER),
        target: MONSTER,
        target_incarnation: world.combatant(MONSTER).unwrap().incarnation(),
        death_blow: None,
        amount: 0,
        current: 100,
        maximum: 100,
        killed: false,
        revision: 0,
    };
    population.ingest_provocation(impact, &world, 3, true);
    assert_eq!(population.npcs[&MONSTER].target, Some(BYSTANDER));
}

#[test]
fn matching_faction_bits_and_nonattackable_targets_are_excluded() {
    use bace_entity::{EntityProperties, PropertyFamily as F, PropertyValue as V};
    let (mut world, mut population) = encounter(0);
    for (actor, family, id, value) in [
        (MONSTER, F::Int, 281, V::Int(6)),
        (BYSTANDER, F::Int, 281, V::Int(2)),
        (ATTACKER, F::Bool, 19, V::Bool(false)),
    ] {
        let mut properties = EntityProperties::new(2).unwrap();
        properties
            .adopt(properties.propose(family, id, Some(value)).unwrap())
            .unwrap();
        world.register_properties(actor, properties).unwrap();
    }
    population.think(&mut world, &mut Combat::new(8), 1, |_| false);
    assert_eq!(population.npcs[&MONSTER].target, None);
}

#[test]
fn no_damage_fallback_samples_eligible_targets_and_never_rerolls_a_current_one() {
    let (world, mut population) = encounter(0);
    let npc = population.npcs.get_mut(&MONSTER).unwrap();
    npc.tactics.choice = 1;
    let mut awareness = Awareness {
        current_target: None,
        visual_range_squared: 25.,
        chase_range_squared: 25.,
        target_locked: false,
        monsters_only: false,
    };
    let candidates: Vec<_> = world
        .states()
        .map(|(id, cell, _)| (id, Some(cell)))
        .collect();
    for (roll, expected) in [(0, BYSTANDER), (1, ATTACKER)] {
        let mut draws = vec![];
        let selected = targeting::select(
            &world,
            MONSTER,
            npc,
            awareness,
            &|_| (false, None),
            &candidates,
            |bound| {
                draws.push(bound);
                Ok(roll)
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(selected.0, expected);
        assert_eq!(draws, [2]);
    }
    npc.target = Some(BYSTANDER);
    awareness.current_target = Some(BYSTANDER.0);
    let selected = targeting::select(
        &world,
        MONSTER,
        npc,
        awareness,
        &|_| (false, None),
        &candidates,
        |_| Err(PveError::InvalidRandom),
    )
    .unwrap()
    .unwrap();
    assert_eq!(selected.0, BYSTANDER);
}

#[test]
fn home_leash_signals_previous_attack_target_once_before_returning() {
    let (mut world, mut population) = encounter(0);
    let npc = population.npcs.get_mut(&MONSTER).unwrap();
    npc.target = Some(ATTACKER);
    npc.home = Some((CELL, Vec3::new(200., 10., 0.5)));
    let mut combat = Combat::new(8);
    for tick in 1..=2 {
        population.think(&mut world, &mut combat, tick, |_| false);
    }
    let signal = population.take_monster_emote().unwrap();
    assert_eq!(signal.target.unwrap().0, ATTACKER);
    assert_eq!(signal.cue.triggers()[0].as_ref().unwrap().category, 19);
    assert!(population.take_monster_emote().is_none());
    assert_eq!(population.npcs[&MONSTER].target, None);
}

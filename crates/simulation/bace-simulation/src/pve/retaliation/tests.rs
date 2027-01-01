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

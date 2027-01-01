use super::*;
#[test]
fn reported_melee_fault_retires_action_but_preserves_attack_deadline() {
    let (mut combat, mut world) = fixture();
    for id in 1..=2 {
        combat
            .register_physical(EntityId(id), Arc::new(prepared(id == 1)), &world)
            .unwrap();
    }
    combat
        .apply(&mut world, EntityId(1), CombatRequest::ChangeMode(2), 0.)
        .unwrap();
    combat
        .apply(
            &mut world,
            EntityId(1),
            CombatRequest::TargetedMelee {
                target: EntityId(2),
                height: 2,
                power: 0.5,
            },
            0.,
        )
        .unwrap();
    // Model an already-reported source failure; retirement is a separate owner
    // transition and must not depend on the client sending another cancel.
    combat
        .physical_attacks
        .get_mut(&EntityId(1))
        .unwrap()
        .faulted = true;
    combat.step_internal(&mut world, 0.05, None);
    assert!(!combat.active(EntityId(1)));
    assert!(combat.recovery_pending(EntityId(1), 0.05));
    assert_eq!(world.combatant(EntityId(2)).unwrap().health(), 100);
    assert_eq!(
        combat.apply(
            &mut world,
            EntityId(1),
            CombatRequest::TargetedMelee {
                target: EntityId(2),
                height: 2,
                power: 0.5
            },
            0.05
        ),
        Err(CombatRejection::Busy)
    );
}
#[test]
fn faulted_missile_cannot_discard_submitted_ammunition_until_definite_resolution() {
    let (mut combat, mut world) = fixture();
    let mut p = prepared(true);
    let mut launcher = p.main.clone().unwrap();
    launcher.entity = 101;
    let mut ammo = launcher.clone();
    ammo.entity = 202;
    ammo.revision = 5;
    p.launcher = Some(launcher);
    p.ammunition = Some(ammo);
    p.missile = Some(PhysicalMissileSpec {
        ammunition_count: 1,
        speed: 20.,
        radius: 0.1,
        gravity: false,
        tracking: false,
        attack_motion: 0x4000001e,
        launch_seconds: 0.,
        duration_seconds: 0.5,
        damage_modifier: 1.,
    });
    combat
        .register_physical(EntityId(1), Arc::new(p), &world)
        .unwrap();
    combat
        .register_physical(EntityId(2), Arc::new(prepared(false)), &world)
        .unwrap();
    combat.supply_missile_id(EntityId(1000), &world).unwrap();
    combat
        .apply(&mut world, EntityId(1), CombatRequest::ChangeMode(4), 0.)
        .unwrap();
    combat
        .apply(
            &mut world,
            EntityId(1),
            CombatRequest::TargetedMissile {
                target: EntityId(2),
                height: 2,
                accuracy: 0.5,
            },
            0.,
        )
        .unwrap();
    combat.step_internal(&mut world, 0.1, None);
    let launch = combat.take_launch().unwrap();
    combat.missiles.get_mut(&launch.operation).unwrap().faulted = true;
    combat.step_internal(&mut world, 10., None);
    assert_eq!(combat.pending_launch(launch.operation), Some(&launch));
    combat.reject_launch(launch.operation, &mut world).unwrap();
    assert!(combat.pending_launch(launch.operation).is_none());
    assert_eq!(combat.available_missile_ids(), 0);
    assert!(world.projectile(EntityId(1000)).is_none());
}

fn missile_fixture() -> (Combat, World, EntityId, EntityId) {
    let (mut combat, mut world) = fixture();
    let actor = EntityId(1);
    let id = EntityId(1000);
    combat
        .register_physical(actor, Arc::new(missile_attack_profile()), &world)
        .unwrap();
    combat
        .register_physical(EntityId(2), Arc::new(prepared(false)), &world)
        .unwrap();
    combat.supply_missile_id(id, &world).unwrap();
    combat
        .apply(&mut world, actor, CombatRequest::ChangeMode(4), 0.)
        .unwrap();
    (combat, world, actor, id)
}

#[test]
fn refill_during_windup_cannot_overflow_the_pool() {
    let (mut combat, mut world, actor, id) = missile_fixture();
    combat
        .apply(
            &mut world,
            actor,
            CombatRequest::TargetedMissile {
                target: EntityId(2),
                height: 2,
                accuracy: 0.5,
            },
            0.,
        )
        .unwrap();
    assert!(combat.supply_missile_id(id, &world).is_err());
    for next in 0..combat.capacity {
        combat
            .supply_missile_id(EntityId(2000 + next as u32), &world)
            .unwrap();
    }
    combat.cancel_player_attack(&mut world, actor).unwrap();
    assert_eq!(combat.available_missile_ids(), combat.capacity);
    assert!(!combat.reserves_projectile(id));
}

#[test]
fn only_never_submitted_missiles_return_to_the_local_pool() {
    let (mut combat, mut world, actor, id) = missile_fixture();
    let mut previous = 0;
    for cycle in 0..=64 {
        let now = f64::from(cycle) * 10.;
        combat
            .apply(
                &mut world,
                actor,
                CombatRequest::TargetedMissile {
                    target: EntityId(2),
                    height: 2,
                    accuracy: 0.5,
                },
                now,
            )
            .unwrap();
        let operation = combat.next_attack;
        assert!(operation > previous);
        assert!(combat.retry_launch(previous).is_err());
        assert!(combat.retry_launch(operation).is_err());
        assert!(combat.take_launch().is_none());
        assert_eq!(combat.available_missile_ids(), 0);
        assert_eq!(combat.missiles[&operation].proposal.projectile, id.0);
        if cycle == 64 {
            combat.step_internal(&mut world, now + 0.1, None);
            break;
        }
        if cycle % 2 == 0 {
            combat.cancel_player_attack(&mut world, actor).unwrap();
            combat.cancel_player_attack(&mut world, actor).unwrap();
        } else {
            combat.missiles.get_mut(&operation).unwrap().faulted = true;
            combat.cleanup_physical_faults(&mut world);
            combat.cleanup_physical_faults(&mut world);
        }
        assert!(combat.missiles.is_empty());
        assert_eq!(combat.available_missile_ids(), 1);
        assert!(world.projectile(id).is_none());
        previous = operation;
    }
    let launch = combat.take_launch().unwrap();
    assert_eq!(
        combat.cancel_player_attack(&mut world, actor),
        Err(CombatRejection::Busy)
    );
    combat.retry_launch(launch.operation).unwrap();
    combat.retry_launch(launch.operation).unwrap();
    assert_eq!(combat.take_launch(), Some(launch.clone()));
    assert!(combat.take_launch().is_none());
    combat
        .confirm_launch(
            PhysicalLaunchReceipt {
                operation: launch.operation,
                ammunition: launch.ammunition,
                before_revision: 5,
                after_revision: 6,
                remaining: 0,
            },
            &mut world,
        )
        .unwrap();
    combat.cancel_player_attack(&mut world, actor).unwrap();
    assert!(world.projectile(id).is_some());
    combat.missiles.get_mut(&launch.operation).unwrap().faulted = true;
    combat.cleanup_physical_faults(&mut world);
    assert!(world.projectile(id).is_none());
    assert_eq!(combat.available_missile_ids(), 0);
}

fn replace_body(world: &mut World, target: EntityId) {
    let before = world.combatant(target).unwrap();
    let profile = before.profile().clone();
    let generation = before.incarnation();
    let guid = before.body_guid();
    let actor = world.remove(target).unwrap();
    world.insert(actor).unwrap();
    let mut next = Combatant::new(profile)
        .unwrap()
        .with_resources(
            Some(VitalPool {
                current: 100,
                maximum: 100,
            }),
            Some(VitalPool {
                current: 100,
                maximum: 100,
            }),
        )
        .unwrap();
    if next.profile().player {
        next.stamp_incarnation(generation).unwrap();
    }
    world.register_combatant(target, next).unwrap();
    let after = world.combatant(target).unwrap();
    assert_eq!(generation, after.incarnation());
    assert_ne!(guid, after.body_guid());
}

#[test]
fn old_swing_or_queued_approach_cannot_cross_same_session_or_npc_readmission() {
    for (actor, target) in [(EntityId(1), EntityId(2)), (EntityId(2), EntityId(1))] {
        for (physical, queued) in [(false, false), (true, false), (true, true)] {
            let (mut combat, mut world) = fixture();
            world
                .combatant_mut(EntityId(1))
                .unwrap()
                .stamp_incarnation(41)
                .unwrap();
            if physical {
                for id in [actor, target] {
                    combat
                        .register_physical(id, Arc::new(prepared(id.0 == 1)), &world)
                        .unwrap();
                }
            }
            if queued {
                combat.enable_physical_driver(actor);
            }
            combat
                .apply(&mut world, actor, CombatRequest::ChangeMode(2), 0.)
                .unwrap();
            combat
                .apply(
                    &mut world,
                    actor,
                    CombatRequest::TargetedMelee {
                        target,
                        height: 2,
                        power: 0.5,
                    },
                    0.,
                )
                .unwrap();
            assert!(combat.active(actor));
            replace_body(&mut world, target);
            for t in [0.06, 0.6, 1.1] {
                combat.step_internal(&mut world, t, None);
            }
            assert!(!combat.active(actor));
            assert_eq!(world.combatant(target).unwrap().health(), 100);
            assert!(
                !combat
                    .events
                    .iter()
                    .any(|e| matches!(e, CombatEvent::Damage { .. }))
            );
        }
    }
}

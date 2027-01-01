//! BetterACE coverage extension. ACE-World 0.9.295 and approved DAT spell
//! 1785 use nine shots over 360 degrees at speed 2 and range 4.5.
mod magic_common;
use magic_common::*;
fn run(distance: f32, heading: f32, wall: Option<Aabb>, speed: f32) -> (u32, usize) {
    let mut k = if distance == 5. && heading == 0. && wall.is_none() {
        kernel(64)
    } else {
        kernel_scene::<2>(
            64,
            false,
            false,
            true,
            heading,
            None,
            (8, distance, wall.into_iter().collect()),
        )
    };
    let mut ring = shot(ProjectileShape::Ring, 9);
    ring.speed = speed;
    let mut attack = spell(101, SpellEffect::Projectile(ring));
    attack.spell.range_constant = 4.5;
    k.register_magic_spell(attack).unwrap();
    for id in 1000..1009 {
        k.supply_projectile_id(EntityId(id)).unwrap();
    }
    k.enqueue(Command::Cast {
        context: context(1),
        request: CastRequest::Targeted {
            target: EntityId(1),
            spell: 101,
        },
    })
    .unwrap();
    let mut created = 0;
    let mut first = usize::MAX;
    let mut elapsed = 0;
    for _ in 0..120 {
        for event in step(&mut k) {
            if let MagicEvent::ProjectileCreated { .. } = event {
                created += 1;
            }
        }
        if created > 0 {
            elapsed += 1;
        }
        let health = k
            .world()
            .vital(EntityId(2), EntityVital::Health)
            .unwrap()
            .current;
        if health < 50 {
            first = first.min(elapsed);
        }
        assert_eq!(
            k.world()
                .vital(EntityId(1), EntityVital::Health)
                .unwrap()
                .current,
            50
        );
    }
    assert_eq!(created, 9);
    (
        k.world()
            .vital(EntityId(2), EntityVital::Health)
            .unwrap()
            .current,
        first,
    )
}
#[test]
fn covers_center_to_spawn_and_the_shared_sector_edge_once() {
    let edge = std::f32::consts::PI / 9.;
    for heading in [0., edge - 0.0001, edge, edge + 0.0001, -edge] {
        let (health, tick) = run(1.01, heading, None, 2.);
        assert_eq!(health, 30, "heading {heading}");
        assert!(tick <= 2);
        let (health, tick) = run(3.95, heading, None, 2.);
        assert_eq!(health, 30, "heading {heading}");
        assert!(tick > 20, "ring contacts must travel to their victims");
    }
}
#[test]
fn continuous_sweep_clips_at_range_and_respects_walls_on_both_paths() {
    let edge = std::f32::consts::PI / 9.;
    assert_eq!(run(3.35, edge, None, 120.).0, 30);
    assert_eq!(run(5.2, edge, None, 120.).0, 50);
    // A thin wall that blocks the target's radial path but neither center ray.
    let wall = Aabb::new(Vec3::new(-0.1, 1.9, 0.), Vec3::new(0.1, 2.1, 2.)).unwrap();
    assert_eq!(run(3.95, edge, Some(wall), 2.).0, 50);
    // The ordinary source launch skips this wall between caster and spawn.
    let wall = Aabb::new(Vec3::new(-2., 0.7, 0.), Vec3::new(2., 0.8, 2.)).unwrap();
    assert_eq!(run(2.5, 0., Some(wall), 2.).0, 50);
}

#[test]
fn monster_dark_vortex_uses_untargeted_dat_mask_after_attack_selection() {
    let mut k = kernel_fixture_heading(64, false, false, true, std::f32::consts::PI);
    let mut vortex = shot(ProjectileShape::Ring, 9);
    vortex.template = 33498;
    vortex.speed = 1.8;
    let mut attack = spell(3931, SpellEffect::Projectile(vortex));
    attack.spell.harmful = true;
    attack.spell.range_constant = 10.;
    k.register_magic_spell(attack).unwrap();
    k.register_magic_target_mask(3931, 0).unwrap();
    for id in 1000..1009 {
        k.supply_projectile_id(EntityId(id)).unwrap();
    }
    k.cast_from_server(
        bace_gameplay_api::CastOrigin::Monster {
            actor: EntityId(2),
            event: 1,
        },
        CastRequest::Targeted {
            target: EntityId(1),
            spell: 3931,
        },
    )
    .unwrap();
    let mut velocities = Vec::new();
    for _ in 0..120 {
        for event in step(&mut k) {
            if let MagicEvent::ProjectileCreated { velocity, .. } = event {
                velocities.push(velocity);
            }
        }
    }
    assert_eq!(velocities.len(), 9);
    let sum = velocities
        .iter()
        .fold(Vec3::ZERO, |sum, velocity| sum + *velocity);
    assert!(sum.x.abs() < 0.01 && sum.y.abs() < 0.01);
    assert_eq!(
        k.world()
            .vital(EntityId(1), EntityVital::Health)
            .unwrap()
            .current,
        30
    );
}

use bace_entity::Actor;
use bace_geometry::{Aabb, Vec3};
use bace_motion::Capabilities;
use bace_physics::{Body, SyntheticScene};
use bace_types::{CellId, EntityId};
use bace_world::{PreparedCellVisibility, VisibilityError, World, visibility_distance_squared};
fn add(world: &mut World, id: u32, cell: u32, position: Vec3) {
    let actor = actor(world, id, cell, position);
    world.insert(actor).unwrap();
}
fn actor(world: &mut World, id: u32, cell: u32, position: Vec3) -> Actor {
    let cell = CellId(cell);
    if world.scene(cell).is_err() {
        world
            .register_scene(
                cell,
                SyntheticScene::new(
                    -1000.0,
                    Aabb::new(
                        Vec3::new(-2000.0, -2000.0, -2000.0),
                        Vec3::new(2000.0, 2000.0, 20000.0),
                    )
                    .unwrap(),
                    vec![],
                )
                .unwrap(),
            )
            .unwrap();
    }
    let body = Body::spawn(
        world.scene(cell).unwrap(),
        position,
        0.1,
        Capabilities {
            speed: 0.0,
            jump_impulse: 0.0,
        },
    )
    .unwrap();
    Actor {
        id: EntityId(id),
        cell,
        body,
    }
}
#[test]
fn summon_is_visible_immediately_after_an_empty_query_and_disappears_on_removal() {
    let mut world = World::default();
    let owner = EntityId(1);
    add(&mut world, 1, 0x10100001, Vec3::ZERO);
    let mut output = Vec::new();
    world.visibility_candidates(owner, &mut output, 8).unwrap();
    assert!(output.is_empty());
    let summon = actor(&mut world, 2, 0x10100001, Vec3::new(2., 0., 0.5));
    world
        .insert_damage_owned(summon, owner)
        .map_err(|(error, _)| error)
        .unwrap();
    world.visibility_candidates(owner, &mut output, 8).unwrap();
    assert_eq!(output.len(), 1);
    assert_eq!(output[0].entity, EntityId(2));
    world.remove(EntityId(2)).unwrap();
    world.visibility_candidates(owner, &mut output, 8).unwrap();
    assert!(output.is_empty());
}
#[test]
fn warm_membership_respects_replaced_and_unloaded_indoor_metadata() {
    let mut world = World::default();
    let owner = EntityId(1);
    add(&mut world, 1, 0x10100100, Vec3::ZERO);
    add(&mut world, 2, 0x10100102, Vec3::new(2., 0., 0.5));
    world.install_cell_visibility(metadata()).unwrap();
    let mut output = Vec::new();
    for _ in 0..2 {
        world.visibility_candidates(owner, &mut output, 8).unwrap();
        assert_eq!(output.len(), 1);
        assert_eq!(output[0].entity, EntityId(2));
    }
    let mut rows = metadata();
    rows[0].visible_cells = vec![].into();
    world.install_cell_visibility(rows).unwrap();
    world.visibility_candidates(owner, &mut output, 8).unwrap();
    assert!(output.is_empty());
    world.remove_visibility_region(0x1010);
    assert_eq!(
        world.visibility_candidates(owner, &mut output, 8),
        Err(VisibilityError::MissingCell)
    );
    assert!(output.is_empty());
}
fn metadata() -> Vec<PreparedCellVisibility> {
    vec![
        PreparedCellVisibility {
            cell: CellId(0x10100100),
            seen_outside: false,
            visible_cells: vec![CellId(0x10100102)].into(),
        },
        PreparedCellVisibility {
            cell: CellId(0x10100101),
            seen_outside: true,
            visible_cells: vec![CellId(0x10100100)].into(),
        },
        PreparedCellVisibility {
            cell: CellId(0x10100102),
            seen_outside: false,
            visible_cells: vec![].into(),
        },
    ]
}
#[test]
fn outdoor_and_indoor_pvs_preserve_seen_outside_and_one_level_visible_cells() {
    let mut world = World::default();
    world.install_cell_visibility(metadata()).unwrap();
    let targets = [
        0x10100001, 0x11100001, 0x12100001, 0x10100100, 0x10100101, 0x10100102,
    ];
    for (i, cell) in targets.into_iter().enumerate() {
        add(
            &mut world,
            2 + i as u32,
            cell,
            Vec3::new(i as f32, 0.0, 0.5),
        );
    }
    add(&mut world, 1, 0x10100001, Vec3::new(100., 0., 0.5));
    let mut output = Vec::new();
    world
        .visibility_candidates(EntityId(1), &mut output, 32)
        .unwrap();
    assert_eq!(
        output.iter().map(|c| c.entity.0).collect::<Vec<_>>(),
        vec![2, 3, 6]
    );
    world
        .teleport(EntityId(1), CellId(0x10100100), Vec3::new(100., 0., 0.5))
        .unwrap();
    world
        .visibility_candidates(EntityId(1), &mut output, 32)
        .unwrap();
    assert_eq!(
        output.iter().map(|c| c.entity.0).collect::<Vec<_>>(),
        vec![5, 7]
    );
    world
        .teleport(EntityId(1), CellId(0x10100101), Vec3::new(100., 0., 0.5))
        .unwrap();
    world
        .visibility_candidates(EntityId(1), &mut output, 32)
        .unwrap();
    assert_eq!(
        output.iter().map(|c| c.entity.0).collect::<Vec<_>>(),
        vec![2, 3, 5, 6]
    );
    assert!(
        !output.iter().any(|c| c.entity == EntityId(7)),
        "PVS is not transitive through visible rooms"
    );
}
#[test]
fn accepted_teleport_retirement_and_projectile_cells_invalidate_the_id_index() {
    let mut world = World::default();
    add(&mut world, 1, 0x10100001, Vec3::ZERO);
    add(&mut world, 2, 0x11100001, Vec3::new(1., 0., 0.5));
    add(&mut world, 3, 0x12100001, Vec3::new(2., 0., 0.5));
    let mut output = Vec::new();
    world
        .visibility_candidates(EntityId(1), &mut output, 32)
        .unwrap();
    assert_eq!(output.len(), 1);
    world
        .teleport(EntityId(2), CellId(0x12100001), Vec3::new(1., 0., 0.5))
        .unwrap();
    world
        .visibility_candidates(EntityId(1), &mut output, 32)
        .unwrap();
    assert!(output.is_empty());
    world
        .insert_projectile(
            EntityId(100),
            bace_world::OwnedProjectile {
                cell: CellId(0x10100001),
                source: EntityId(1),
                target: None,
                body: bace_physics::ProjectileBody::new(
                    Vec3::new(10., 0., 1.),
                    Vec3::ZERO,
                    0.1,
                    0.0,
                    1.0,
                )
                .unwrap(),
            },
        )
        .map_err(|(e, _)| e)
        .unwrap();
    world
        .visibility_candidates(EntityId(1), &mut output, 32)
        .unwrap();
    assert_eq!(output[0].entity, EntityId(100));
    world.remove_projectile(EntityId(100));
    world
        .visibility_candidates(EntityId(1), &mut output, 32)
        .unwrap();
    assert!(output.is_empty());
}
#[test]
fn invalid_or_missing_pvs_is_atomic_and_query_capacity_never_returns_a_partial_set() {
    let mut world = World::default();
    let mut rows = metadata();
    rows[1].visible_cells = vec![CellId(0x20200100)].into();
    assert_eq!(
        world.install_cell_visibility(rows),
        Err(VisibilityError::InvalidMetadata)
    );
    assert!(world.cell_visibility(CellId(0x10100100)).is_none());
    assert_eq!(
        world.install_cell_visibility(vec![metadata().remove(0)]),
        Err(VisibilityError::MissingCell)
    );
    add(&mut world, 1, 0x10100001, Vec3::ZERO);
    add(&mut world, 2, 0x10100001, Vec3::new(1., 0., 0.5));
    add(&mut world, 3, 0x10100001, Vec3::new(2., 0., 0.5));
    let mut output = Vec::new();
    assert_eq!(
        world.visibility_candidates(EntityId(1), &mut output, 1),
        Err(VisibilityError::Capacity)
    );
    assert!(output.is_empty());
    add(&mut world, 4, 0x10100100, Vec3::new(3., 0., 0.5));
    assert_eq!(
        world.visibility_candidates(EntityId(1), &mut output, 32),
        Err(VisibilityError::MissingCell)
    );
    assert!(output.is_empty());
}
#[test]
fn source_initial_distance_is_2d_and_accounts_for_landblock_offsets_without_wrap() {
    assert_eq!(
        visibility_distance_squared(
            CellId(0x10100001),
            Vec3::new(190., 10., 0.),
            CellId(0x11100001),
            Vec3::new(1., 10., 10000.)
        )
        .unwrap(),
        9.0
    );
    assert_eq!(
        visibility_distance_squared(CellId(1), Vec3::ZERO, CellId(0xff000001), Vec3::ZERO).unwrap(),
        (255.0f32 * 192.0).powi(2)
    );
}
#[test]
fn independent_original_ace_pvs_and_distance_vectors() {
    let bits = |value: &str| f32::from_bits(u32::from_str_radix(value, 16).unwrap());
    let cell = |value: &str| CellId(u32::from_str_radix(value, 16).unwrap());
    let mut count = 0;
    for row in include_str!("fixtures/visibility.csv")
        .lines()
        .filter(|r| !r.starts_with('#'))
    {
        let v: Vec<_> = row.split(',').collect();
        if v[0] == "distance" {
            let actual = visibility_distance_squared(
                cell(v[1]),
                Vec3::new(bits(v[2]), bits(v[3]), 10000.0),
                cell(v[4]),
                Vec3::new(bits(v[5]), bits(v[6]), -10000.0),
            )
            .unwrap();
            assert_eq!(actual.to_bits(), bits(v[7]).to_bits(), "{row}");
        } else {
            let mut world = World::default();
            world.install_cell_visibility(metadata()).unwrap();
            for (index, target) in [
                0x10100001, 0x11100001, 0x12100001, 0x10100100, 0x10100101, 0x10100102,
            ]
            .into_iter()
            .enumerate()
            {
                add(
                    &mut world,
                    index as u32 + 2,
                    target,
                    Vec3::new(index as f32, 0.0, 0.5),
                );
            }
            add(&mut world, 1, cell(v[1]).0, Vec3::new(100.0, 0.0, 0.5));
            let mut output = Vec::new();
            world
                .visibility_candidates(EntityId(1), &mut output, 32)
                .unwrap();
            let mut pass = world.visibility_pass(&|_| true);
            let mut shared = Vec::new();
            for _ in 0..2 {
                pass.candidates(EntityId(1), &mut shared, 32).unwrap();
                assert_eq!(shared, output, "{row}");
            }
            let expected: Vec<u32> = v[2].split(';').map(|id| id.parse().unwrap()).collect();
            assert_eq!(
                output.iter().map(|c| c.entity.0).collect::<Vec<_>>(),
                expected,
                "{row}"
            );
        }
        count += 1;
    }
    assert_eq!(count, 30);
}

#[test]
#[ignore = "representative bounded visibility-query cost sample; prints local timing"]
fn indexed_visibility_cost_for_two_thousand_actors_and_128_observers() {
    let mut world = World::default();
    for block in 0..16u32 {
        for slot in 0..125u32 {
            let id = ((block * 125 + slot) * 1919) % 2000 + 1;
            let cell = ((0x40 + block / 4) << 24) | ((0x40 + block % 4) << 16) | 1;
            add(
                &mut world,
                id,
                cell,
                Vec3::new((slot % 11) as f32 * 12., (slot / 11) as f32 * 12., 0.5),
            );
        }
    }
    let mut output = Vec::with_capacity(2000);
    let storage = output.as_ptr();
    // Warm index membership once; queries then touch only adjacent cell buckets.
    world
        .visibility_candidates(EntityId(1), &mut output, 2000)
        .unwrap();
    let start = std::time::Instant::now();
    let mut candidates = 0usize;
    for _ in 0..10 {
        for observer in 1..=128 {
            world
                .visibility_candidates(EntityId(observer), &mut output, 2000)
                .unwrap();
            candidates += output.len();
        }
    }
    assert_eq!(output.as_ptr(), storage, "caller buffer is reused");
    eprintln!(
        "2000 actors /128 observers /10 passes: {:?}, {} candidate views, fixed output capacity {}",
        start.elapsed(),
        candidates,
        output.capacity()
    );
}

#[test]
fn launch_captures_reverse_pvs_and_exact_accepted_view_before_projectile_removal() {
    use bace_gameplay_api::{CharacterBinding, SessionId};
    use bace_types::AccountId;
    let mut world = World::default();
    world.install_cell_visibility(metadata()).unwrap();
    add(&mut world, 1, 0x10100100, Vec3::new(1., 2., 3.));
    add(&mut world, 2, 0x10100102, Vec3::new(5., 2., 3.));
    add(&mut world, 3, 0x20200001, Vec3::new(5., 2., 3.));
    let body = bace_physics::ProjectileBody::new(
        Vec3::new(5., 2., 3.),
        Vec3::new(8., 0., 2.),
        0.1,
        -9.8,
        5.,
    )
    .unwrap();
    world
        .insert_projectile(
            EntityId(99),
            bace_world::OwnedProjectile {
                cell: CellId(0x10100102),
                source: EntityId(1),
                target: Some(EntityId(2)),
                body,
            },
        )
        .unwrap_or_else(|_| panic!("projectile insertion"));
    let snapshot = world
        .projectile_launch_snapshot(EntityId(99), 7, |id| {
            (id.0 <= 3).then_some(CharacterBinding {
                session: SessionId(id.0 as u64),
                account: AccountId(id.0 as u64),
                actor: id,
            })
        })
        .unwrap();
    assert_eq!(
        snapshot
            .observers
            .iter()
            .map(|o| o.binding.actor.0)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(snapshot.observers[0].distance_squared, 16.);
    world.remove_projectile(EntityId(99));
    assert_eq!(snapshot.view.position, [5., 2., 3.]);
    assert_eq!(snapshot.view.velocity, [8., 0., 2.]);
    assert_eq!(snapshot.tick, 7);
}

fn crowded_landblock() -> World {
    use bace_entity::{Combatant, CombatantProfile};
    let mut world = World::default();
    for id in 1..=255 {
        let x = (id - 1) / 16;
        let y = (id - 1) % 16;
        let cell = 0x10100001 + (x / 2) * 8 + y / 2;
        add(
            &mut world,
            id,
            cell,
            Vec3::new((x * 12 + 6) as f32, (y * 12 + 6) as f32, 0.5),
        );
        world
            .register_combatant(
                EntityId(id),
                Combatant::new(CombatantProfile {
                    maximum_health: 100,
                    melee_damage: 1,
                    melee_range: 4.,
                    attack_duration: 1.,
                    strike_offsets: vec![0.5],
                    player: true,
                })
                .unwrap(),
            )
            .unwrap();
    }
    world
}

#[test]
fn shared_queries_match_all_directed_distances_and_apply_entry_and_capacity_independently() {
    let mut world = crowded_landblock();
    let mut output = Vec::with_capacity(254);
    let expected: Vec<_> = (1..=255)
        .map(|id| {
            world
                .visibility_candidates(EntityId(id), &mut output, 254)
                .unwrap();
            assert_eq!(output.len(), 254);
            output.clone()
        })
        .collect();
    let checks = std::cell::Cell::new(0);
    let entered = |_: EntityId| {
        checks.set(checks.get() + 1);
        true
    };
    {
        let mut pass = world.visibility_pass(&entered);
        for id in 1..=255 {
            pass.candidates(EntityId(id), &mut output, 254).unwrap();
            assert_eq!(output, expected[id as usize - 1]);
        }
        assert_eq!(checks.get(), 255);
    }
    let mut pass = world.visibility_pass(&|id| id != EntityId(255));
    for _ in 0..2 {
        // A hidden player still consumes the pre-entry candidate budget.
        assert_eq!(
            pass.candidates(EntityId(1), &mut output, 253),
            Err(VisibilityError::Capacity)
        );
        assert!(output.is_empty());
        pass.candidates(EntityId(1), &mut output, 254).unwrap();
        assert_eq!(output, expected[0][..253]);
    }
}

#[test]
#[ignore = "release timing for one crowded landblock, alternating query order"]
fn crowded_visibility_cost_for_255_players() {
    use std::{collections::BTreeSet, hint::black_box, time::Instant};
    let mut world = crowded_landblock();
    let players: BTreeSet<_> = (1..=255).map(EntityId).collect();
    let entered = |id: EntityId| players.contains(&id);
    let mut output = Vec::with_capacity(254);
    const SWEEPS: u32 = 20;
    for round in 0..6 {
        for shared in [round % 2 == 0, round % 2 != 0] {
            let start = Instant::now();
            let mut count = 0;
            for _ in 0..SWEEPS {
                // Match the kernel's 64-outcome ceiling. Each group starts cold.
                for first in (1..=255).step_by(64) {
                    let observers = (first..=(first + 63).min(255)).map(EntityId);
                    if shared {
                        let mut pass = world.visibility_pass(&entered);
                        for id in observers {
                            pass.candidates(id, &mut output, 254).unwrap();
                            count += black_box(&output).len();
                        }
                    } else {
                        for id in observers {
                            world.visibility_candidates(id, &mut output, 254).unwrap();
                            output.retain(|c| {
                                !world
                                    .combatant(c.entity)
                                    .is_some_and(|v| v.profile().player)
                                    || entered(c.entity)
                            });
                            count += black_box(&output).len();
                        }
                    }
                }
            }
            let elapsed = start.elapsed() / SWEEPS;
            assert_eq!(count, SWEEPS as usize * 255 * 254);
            eprintln!(
                "255 observers, 64770 candidates, shared={shared}, time per sweep {elapsed:?}"
            );
        }
    }
}

#[test]
fn shared_targets_follow_exact_room_lists_and_portal_transit() {
    let mut world = World::default();
    world.install_cell_visibility(metadata()).unwrap();
    for (i, cell) in [0x10100100, 0x10100102, 0x10100101, 0x10100001, 0x10100002]
        .into_iter()
        .enumerate()
    {
        add(
            &mut world,
            i as u32 + 1,
            cell,
            Vec3::new(i as f32 * 2., 0., 0.5),
        );
    }
    let epoch = world.actor_state(EntityId(4)).unwrap().1.epoch();
    world
        .begin_portal_transit(&[(EntityId(4), epoch)], 1)
        .unwrap();
    let mut output = Vec::new();
    {
        let mut pass = world.visibility_pass(&|_| true);
        for (id, expected) in [
            (1, vec![2]),
            (2, vec![]),
            (3, vec![1, 5]),
            (5, vec![3]),
            (4, vec![]),
            (5, vec![3]),
        ] {
            pass.candidates(EntityId(id), &mut output, 8).unwrap();
            assert_eq!(
                output.iter().map(|v| v.entity.0).collect::<Vec<_>>(),
                expected
            );
        }
    }
    world.finish_portal_transit(EntityId(4), 1).unwrap();
    world
        .visibility_pass(&|_| true)
        .candidates(EntityId(5), &mut output, 8)
        .unwrap();
    assert_eq!(
        output.iter().map(|v| v.entity.0).collect::<Vec<_>>(),
        [3, 4]
    );
}

#[test]
fn oversized_shared_set_streams_every_target_without_reusing_a_prefix() {
    let mut world = World::default();
    for id in 1..=4098 {
        add(
            &mut world,
            id,
            0x10100001,
            Vec3::new((id % 64) as f32 * 2., (id / 64) as f32 * 2., 0.5),
        );
    }
    let mut pass = world.visibility_pass(&|_| true);
    let mut output = Vec::new();
    for id in [1, 2] {
        pass.candidates(EntityId(id), &mut output, 4097).unwrap();
        assert_eq!(output.len(), 4097);
        assert_eq!(output.last().unwrap().entity, EntityId(4098));
        assert!(output.iter().all(|v| v.entity != EntityId(id)));
    }
}

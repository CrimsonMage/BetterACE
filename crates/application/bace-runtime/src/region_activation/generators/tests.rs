use super::*;
use bace_motion::LocomotionAxes;
use bace_storage_codec::{PackLimits, load_manifest};

fn approved_request(landblock: u16) -> (VerifiedRegionAssets, RegionActivationRequest) {
    let directory = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = load_manifest(&path, PackLimits::default()).unwrap();
    let hash = manifest.content_hash(PackLimits::default()).unwrap();
    let generation = Arc::new(
        manifest
            .open(path.parent().unwrap(), PackLimits::default())
            .unwrap(),
    );
    let assets = VerifiedRegionAssets::open(&RegionAssetManifest {
        portal: directory.join("client_portal.dat"),
        cell: directory.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    })
    .unwrap();
    let request = RegionActivationRequest {
        token: 1,
        activation_epoch: 1,
        landblock,
        generation,
        creature_policy: Some(crate::generator_preparation::CreatureAdmissionPolicy {
            corpse_template: 21,
            think_interval: 30,
            corpse_decay_ticks: 900,
        }),
        treasure_assets: None,
        content_hash: hash,
        aetheria_drop_rate: 0.0,
    };
    (assets, request)
}

fn approved_assets(landblock: u16) -> (VerifiedRegionAssets, PreparedRegionActivation) {
    let (mut assets, request) = approved_request(landblock);
    let region = assets.prepare(&request).unwrap();
    (assets, region)
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn approved_a9b4_doors_and_guards_keep_their_collision_after_placement() {
    let (_, region) = approved_assets(0xa9b4);
    let mut corrected_doors = 0;
    let mut corrected_guards = 0;
    for instance in region.content.instances.iter().filter(|instance| {
        !instance.source.is_link_child && matches!(instance.template.weenie_id, 412 | 37518)
    }) {
        let source = &instance.source;
        let shape = &region.physical[&source.weenie_class_id]
            .as_ref()
            .unwrap()
            .shape;
        let entity = EntityId(source.guid);
        let original = Vec3::new(source.origin_x, source.origin_y, source.origin_z);
        let mut cell = source.obj_cell_id;
        if cell & 0xffff == 0 {
            cell = crate::region_geometry::normalize_outdoor(
                cell | 0xffff,
                original + shape.spheres()[0].center,
            )
            .unwrap()
            .0;
        }
        let visible = region
            .visibility
            .iter()
            .find(|view| view.cell.0 == cell)
            .into_iter()
            .flat_map(|view| view.visible_cells.iter().map(|cell| cell.0))
            .collect::<Vec<_>>();
        cell = region
            .geometry
            .placement_cell(cell, original, shape, &visible)
            .unwrap();
        let accepted = checked_root_position(
            &region.geometry,
            cell,
            original,
            shape,
            entity,
            Settlement::Shallow,
        )
        .unwrap_or_else(|error| panic!("root {:#x}: {error}", entity.0));
        if accepted != original {
            assert_eq!(
                checked_root_position(
                    &region.geometry,
                    cell,
                    original,
                    shape,
                    entity,
                    Settlement::Fixed
                ),
                Err(GeometryError::Invalid)
            );
            assert_eq!((accepted.x, accepted.y), (original.x, original.y));
            assert!(accepted.z > original.z && accepted.z - original.z <= 0.100_01);
            if instance.template.weenie_id == 412 {
                corrected_doors += 1;
            } else {
                corrected_guards += 1;
            }
        }
        assert_eq!(
            checked_root_position(
                &region.geometry,
                cell,
                accepted,
                shape,
                entity,
                Settlement::Shallow
            ),
            Ok(accepted)
        );
        if entity == EntityId(0x7a9b_4003) {
            assert_eq!(
                checked_root_position(
                    &region.geometry,
                    cell,
                    original - Vec3::new(0.0, 0.0, 1.0),
                    shape,
                    entity,
                    Settlement::Shallow,
                ),
                Err(GeometryError::Invalid)
            );
        }
    }
    assert_eq!(corrected_doors, 23);
    assert_eq!(corrected_guards, 2);
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn approved_a9b4_cow_keeps_authored_locomotion_without_sidestepping() {
    let (mut assets, region) = approved_assets(0xa9b4);
    let generator = region
        .content
        .instances
        .iter()
        .find(|instance| instance.source.guid == 0x7a9b_402f)
        .expect("authored Holtburg cow generator");
    assert_eq!(generator.template.weenie_id, 385);
    assert!(
        generator
            .template
            .properties
            .generators
            .iter()
            .any(|profile| profile.weenie_class_id == 14)
    );
    let cow = region.creatures[&14].as_ref().expect("prepared Cow");
    assert!(cow.combat_assets.is_some());
    assert!(cow.blueprint.combat.melee_range > 0.0);
    let profile = &cow.geometry.locomotion.profile;
    assert_eq!(profile.turn.omega.z, -2.0);
    let lateral = profile
        .interpret_axes(
            LocomotionAxes {
                sidestep: 1.0,
                ..LocomotionAxes::default()
            },
            1.0,
        )
        .unwrap();
    assert_eq!(lateral.local_velocity, Vec3::ZERO);
    assert_eq!(lateral.angular_velocity, 0.0);

    let mut budget = 16 * 1024 * 1024;
    let table = assets.cached_motion(0x0900_000d, &mut budget).unwrap();
    assert!(matches!(
        crate::world_admission::prepare_locomotion(&table, table.default_style),
        Err(error) if error == "missing locomotion modifier 6500000f"
    ));
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn approved_b7a6_mites_keep_hand_combat_movement_and_death_programs() {
    let (_, region) = approved_assets(0xb7a6);
    for id in [10, 209, 943, 944, 945, 946] {
        let mite = region.creatures[&id].as_ref().expect("prepared Mite");
        let style = mite.geometry.locomotion.profile.style;
        assert_eq!(style, 0x8000_003c);
        assert_eq!(mite.locomotion_styles.len(), 1);
        assert_eq!(mite.locomotion_styles[0].profile.style, style);
        let expected_speed = if id == 209 { 4.5 } else { 3.75 };
        assert!((mite.geometry.locomotion.server_run_speed() - expected_speed).abs() < 0.0001);
        assert!(mite.blueprint.capabilities.speed > 0.0);
        assert!(mite.geometry.shape.horizontal_radius() > 0.0);
        assert!(mite.blueprint.combat.melee_range > 0.0);
        assert_eq!(mite.physical.as_ref().unwrap().maneuvers.len(), 5);
        assert_eq!(mite.death_motions.len(), 4);
    }
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn approved_a9b4_fletching_forge_keeps_physics_without_attack_assets() {
    let (mut assets, region) = approved_assets(0xa9b4);
    let generator = region
        .content
        .instances
        .iter()
        .find(|instance| instance.source.guid == 0x7a9b_4039)
        .expect("authored Holtburg forge generator");
    assert_eq!(generator.template.weenie_id, 7923);
    assert!(
        generator
            .links
            .iter()
            .any(|link| link.child_guid == 0x7a9b_4062)
    );
    let source = &region.content.templates[&30467];
    let forge = region.creatures[&30467]
        .as_ref()
        .expect("prepared Fletching Forge");
    let physical = region.physical[&30467].as_ref().unwrap();
    assert!(!physical.stationary);
    assert!(!source.properties.body_parts.is_empty());
    assert!(Arc::ptr_eq(&forge.geometry.shape, &physical.shape));
    assert!(Arc::ptr_eq(
        &forge.geometry.locomotion,
        physical.locomotion.as_ref().unwrap()
    ));
    assert_eq!(forge.blueprint.combat.melee_range, 0.0);
    assert!(forge.combat_assets.is_none());
    assert!(forge.physical_motions.is_empty());
    assert!(forge.death_motions.is_empty());

    let mut loadout = crate::generator_equipment::prepare_creature_loadout(
        EntityId(0x8000_0001),
        source,
        &[],
        forge,
        &Default::default(),
    )
    .unwrap();
    assets
        .prepare_npc_loadout_motions(source, &mut loadout, &[], &region.generation)
        .unwrap();
    let original = &forge.geometry.locomotion;
    let refreshed = &loadout.locomotion_styles[0];
    assert_eq!(refreshed.profile.turn.omega, original.profile.turn.omega);
    assert_eq!(refreshed.server_run_speed(), original.server_run_speed());
    assert!(loadout.physical_motions.is_empty());
    assert!(loadout.death_motions.is_empty());
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn holtburg_pathwarden_chest_lock_requires_a_real_placed_root() {
    let (_, region) = approved_assets(0xa9b4);
    let target = EntityId(0x7a9b_4072);
    let batch = region
        .prepare_generator_admission(&BTreeMap::new(), Default::default())
        .unwrap();
    let root = batch
        .admission
        .roots
        .iter()
        .find(|r| r.entity == target)
        .unwrap_or_else(|| {
            panic!(
                "Pathwarden chest held: {:?}",
                batch.held.iter().find(|h| h.0 == target.0)
            )
        });
    let chest = root.chest.as_ref().unwrap();
    assert_eq!(root.location.cell, 0xa9b4_0022);
    assert_eq!(chest.code.as_deref(), Some("pathwardenchestkey"));
    assert_eq!(chest.use_radius, 1.);
    assert!(chest.locked);
    assert!(
        batch
            .admission
            .containers
            .iter()
            .any(|c| c.id == target && !c.open)
    );
    assert!(batch.admission.roots.iter().all(|r| {
        r.chest.is_none()
            || region.content.instances.iter().any(|i| {
                i.source.guid == r.entity.0
                    && i.template.weenie_type == 20
                    && !i.source.is_link_child
            })
    }));
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn procedural_encounter_on_1ab6_slope_requires_one_validated_lift() {
    let (_, region) = approved_assets(0x1ab6);
    let ids = region
        .content
        .encounters
        .iter()
        .map(|encounter| {
            (
                encounter.source.id,
                EntityId(0x8000_0000 + encounter.source.id),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let batch = region
        .prepare_generator_admission(&ids, Default::default())
        .unwrap();
    assert!(batch.held.is_empty(), "{:?}", batch.held);
    let entity = ids[&10232];
    let root = batch
        .admission
        .roots
        .iter()
        .find(|r| r.entity == entity)
        .unwrap();
    let cell = 0x1ab6_0019;
    let (_, ground) =
        crate::region_geometry::encounter_position(&region.geometry, 0x1ab6, 3, 0).unwrap();
    assert_eq!(root.location.cell, cell);
    assert_eq!(root.location.origin, [72.0, 0.5, ground.z + 0.005]);
    let shape = &root.shape;
    assert_eq!(
        region
            .geometry
            .validate_placement(cell, ground, shape, &[], entity.0),
        Err(GeometryError::Invalid)
    );
    let accepted = Vec3::new(72.0, 0.5, root.location.origin[2]);
    region
        .geometry
        .validate_placement(cell, accepted, shape, &[], entity.0)
        .unwrap();
    assert_eq!(
        checked_root_position(
            &region.geometry,
            cell,
            ground - Vec3::new(0., 0., 1.),
            shape,
            entity,
            Settlement::TerrainGenerator
        ),
        Err(GeometryError::Invalid)
    );
    assert_eq!(
        checked_root_position(
            &region.geometry,
            0x1ab6_ffff,
            ground,
            shape,
            entity,
            Settlement::TerrainGenerator
        ),
        Err(GeometryError::MissingCell)
    );
}

#[test]
fn extended_lift_requires_a_sampled_ethereal_generator_on_bare_terrain() {
    // A synthetic 3:1 slope puts the primary sphere more than 100 mm
    // inside the slope along the vertical axis. A 7:1 cliff exceeds 500 mm.
    let terrain = |rise| {
        let mut land = bace_dat::RegionLand {
            region_number: 0,
            version: 1,
            name: String::new(),
            block_length: 255,
            block_width: 255,
            square_length: 24.0,
            landblock_length: 8,
            vertices_per_cell: 1,
            maximum_object_height: 100.0,
            sky_height: 1000.0,
            road_width: 0.0,
            heights: [0.0; 256],
        };
        land.heights[1] = rise;
        let block = bace_dat::Landblock {
            id: 0x1111_ffff,
            has_objects: false,
            terrain: [0; 81],
            heights: std::array::from_fn(|i| u8::from(i >= 9)),
        };
        GeometryRegion::prepare(crate::region_geometry::terrain_cells(&block, &land).unwrap())
            .unwrap()
    };
    let geometry = terrain(72.0);
    let (cell, ground) =
        crate::region_geometry::encounter_position(&geometry, 0x1111, 0, 0).unwrap();
    let mut shape = CollisionShape::prepare(
        vec![bace_physics::CollisionSphere {
            center: Vec3::new(0.0, 0.0, 0.1),
            radius: 0.1,
        }],
        0.0,
        0.0,
    )
    .unwrap();
    let entity = EntityId(0x8000_0001);
    let attempt = |region: &GeometryRegion, pos, body: &CollisionShape, settlement| {
        checked_root_position(region, cell, pos, body, entity, settlement)
    };
    let generator = Settlement::TerrainGenerator;
    let invalid = Err(GeometryError::Invalid);
    assert_eq!(attempt(&geometry, ground, &shape, generator), invalid);
    shape.set_ethereal(true);
    let accepted = attempt(&geometry, ground, &shape, generator).unwrap();
    assert_eq!((accepted.x, accepted.y), (ground.x, ground.y));
    assert!(accepted.z > ground.z + 0.1 && accepted.z <= ground.z + 0.5);
    geometry
        .validate_placement(cell, accepted, &shape, &[], entity.0)
        .unwrap();
    for policy in [Settlement::Fixed, Settlement::Shallow] {
        assert_eq!(attempt(&geometry, ground, &shape, policy), invalid);
    }
    // Even an otherwise recoverable point slightly below the sampled ground
    // must not be granted the extended search.
    assert_eq!(
        attempt(
            &geometry,
            ground - Vec3::new(0., 0., 0.05),
            &shape,
            generator
        ),
        invalid
    );
    let building = geometry.clone().with_building_cells(&[cell]).unwrap();
    assert_eq!(attempt(&building, ground, &shape, generator), invalid);
    let cliff = terrain(168.0);
    let (_, at_cliff) = crate::region_geometry::encounter_position(&cliff, 0x1111, 0, 0).unwrap();
    assert_eq!(attempt(&cliff, at_cliff, &shape, generator), invalid);
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn approved_steep_encounters_retain_their_cells_and_collision_shapes() {
    // Patches v0.9.295 encounters held on entry, including a triangle seam.
    let cases: &[(u16, &[u32])] = &[
        (0x1863, &[8220]),
        (0x2727, &[21521]),
        (0x2e1e, &[29304, 29306]),
        (0x2e1f, &[29311]),
        (0x482b, &[53958]),
        (0x5b15, &[62994]),
        (0x888b, &[84078]),
        (0xa810, &[110604]),
        (0xc717, &[135672, 135674]),
        (0xc816, &[136436]),
        (0xdd27, &[151617]),
    ];
    let (mut assets, mut request) = approved_request(cases[0].0);
    for &(landblock, encounters) in cases {
        request.landblock = landblock;
        let region = assets.prepare(&request).unwrap();
        let ids = region
            .content
            .encounters
            .iter()
            .map(|e| (e.source.id, EntityId(0x8000_0000 + e.source.id)))
            .collect::<BTreeMap<_, _>>();
        let batch = region
            .prepare_generator_admission(&ids, Default::default())
            .unwrap();
        assert!(batch.held.is_empty(), "{landblock:04x} {:?}", batch.held);
        for id in encounters {
            let source = &region
                .content
                .encounters
                .iter()
                .find(|e| e.source.id == *id)
                .unwrap()
                .source;
            let entity = ids[id];
            let root = batch
                .admission
                .roots
                .iter()
                .find(|r| r.entity == entity)
                .unwrap();
            let (cell, ground) = crate::region_geometry::encounter_position(
                &region.geometry,
                landblock,
                source.cell_x,
                source.cell_y,
            )
            .unwrap();
            let [x, y, z] = root.location.origin;
            assert_eq!((root.location.cell, x, y), (cell, ground.x, ground.y));
            assert!(z > ground.z + 0.1 && z <= ground.z + 0.5, "{id}");
            let shape = &region.physical[&source.weenie_class_id]
                .as_ref()
                .unwrap()
                .shape;
            assert!(Arc::ptr_eq(&root.shape, shape));
            assert_eq!(
                region.geometry.validate_placement(
                    cell,
                    Vec3::new(x, y, z - 0.005),
                    shape,
                    &[],
                    entity.0,
                ),
                Err(GeometryError::Invalid),
                "encounter {id} should stop at its first valid lift",
            );
            assert_eq!(
                checked_root_position(
                    &region.geometry,
                    cell,
                    ground,
                    shape,
                    entity,
                    Settlement::Shallow
                ),
                Err(GeometryError::Invalid),
                "{id}",
            );
            region
                .geometry
                .validate_placement(cell, Vec3::new(x, y, z), shape, &[], entity.0)
                .unwrap();
        }
    }
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn holtburg_gambler_chest_has_the_authored_byte_capacities() {
    let (_, region) = approved_assets(0xa9b2);
    let batch = region
        .prepare_generator_admission(&BTreeMap::new(), Default::default())
        .unwrap();
    let root = batch
        .admission
        .roots
        .iter()
        .find(|r| r.entity == EntityId(0x7a9b_200a))
        .unwrap();
    let container = batch
        .admission
        .containers
        .iter()
        .find(|c| c.id == root.entity)
        .unwrap();
    assert_eq!((container.slots, container.pack_slots), (255, 255));
}

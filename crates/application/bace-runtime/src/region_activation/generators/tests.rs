use super::*;
use bace_motion::LocomotionAxes;
use bace_storage_codec::{PackLimits, load_manifest};

fn approved_a9b4_assets() -> (VerifiedRegionAssets, PreparedRegionActivation) {
    let directory = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = load_manifest(&path, PackLimits::default()).unwrap();
    let hash = manifest.content_hash(PackLimits::default()).unwrap();
    let generation = Arc::new(
        manifest
            .open(path.parent().unwrap(), PackLimits::default())
            .unwrap(),
    );
    let mut assets = VerifiedRegionAssets::open(&RegionAssetManifest {
        portal: directory.join("client_portal.dat"),
        cell: directory.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    })
    .unwrap();
    let region = assets
        .prepare(&RegionActivationRequest {
            token: 1,
            activation_epoch: 1,
            landblock: 0xa9b4,
            generation,
            creature_policy: Some(crate::generator_preparation::CreatureAdmissionPolicy {
                corpse_template: 21,
                think_interval: 30,
                corpse_decay_ticks: 900,
            }),
            treasure_assets: None,
            content_hash: hash,
            aetheria_drop_rate: 0.0,
        })
        .unwrap();
    (assets, region)
}

#[test]
#[ignore = "requires approved retail DATs and accepted world pack"]
fn approved_a9b4_doors_and_guards_keep_their_collision_after_placement() {
    let (_, region) = approved_a9b4_assets();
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
        let accepted = checked_root_position(&region.geometry, cell, original, shape, entity, true)
            .unwrap_or_else(|error| panic!("root {:#x}: {error}", entity.0));
        if accepted != original {
            assert_eq!(
                checked_root_position(&region.geometry, cell, original, shape, entity, false),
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
            checked_root_position(&region.geometry, cell, accepted, shape, entity, true),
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
                    true,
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
    let (mut assets, region) = approved_a9b4_assets();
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
fn approved_a9b4_fletching_forge_keeps_physics_without_attack_assets() {
    let (mut assets, region) = approved_a9b4_assets();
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
    let (_, region) = approved_a9b4_assets();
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

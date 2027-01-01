use crate::{
    generator_preparation::CreatureAdmissionPolicy,
    region_activation::{RegionActivationRequest, RegionAssetManifest, VerifiedRegionAssets},
};
use bace_storage_codec::{PackLimits, load_manifest};
use std::{path::PathBuf, sync::Arc};

fn approved_dwelling_request() -> (VerifiedRegionAssets, RegionActivationRequest) {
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
        landblock: 0x0200,
        generation,
        creature_policy: Some(CreatureAdmissionPolicy {
            corpse_template: 1,
            think_interval: 30,
            corpse_decay_ticks: 900,
        }),
        treasure_assets: None,
        content_hash: hash,
        aetheria_drop_rate: 0.,
    };
    (assets, request)
}

#[test]
#[ignore = "requires approved world pack and DATs"]
fn authentic_dwelling_roots_are_unique_and_linked_on_restart() {
    let (mut assets, request) = approved_dwelling_request();
    let p = assets.prepare(&request).unwrap();
    let links = super::links(&p.content).unwrap();
    assert!(!links.is_empty());
    let mut items = super::PreparedWorldRegionItems::default();
    let mut sources = std::collections::BTreeMap::new();
    super::prepare(&p, &mut items, &mut sources).unwrap();
    let n = links.len();
    assert_eq!(items.roots.len(), n);
    for root in &items.roots {
        let [x, y, z] = root.location.origin;
        p.geometry
            .validate_authored_static_placement(
                root.location.cell,
                bace_geometry::Vec3::new(x, y, z),
                &root.shape,
            )
            .unwrap_or_else(|e| {
                panic!(
                    "root {:x} cell {:x}: {e}",
                    root.entity.0, root.location.cell
                )
            });
    }
    assert!(
        sources
            .values()
            .any(|s| s.item.entity.state.weenie_type == 56)
    );
    for source in sources.values_mut() {
        source.item.persisted_version = 1;
    }
    super::prepare(&p, &mut items, &mut sources).unwrap();
    assert_eq!(
        (items.roots.len(), items.containers.len(), items.items.len()),
        (n, n, n)
    );
    sources.values_mut().next().unwrap().item.placement = None;
    assert!(super::prepare(&p, &mut items, &mut sources).is_err());
}

#[test]
#[ignore = "requires approved world pack and DATs"]
fn occupied_hook_reloads_child_visuals_without_replacing_the_container() {
    use bace_storage_codec::{ItemPlacementV2, PackKey, PackLookup};
    use bace_types::EntityId;
    let (mut assets, request) = approved_dwelling_request();
    crate::region_activation::startup::load_startup_world_index(&request.generation, 1).unwrap();
    let p = assets.prepare(&request).unwrap();
    let mut items = super::PreparedWorldRegionItems::default();
    let mut sources = std::collections::BTreeMap::new();
    super::prepare(&p, &mut items, &mut sources).unwrap();
    let hook = *sources
        .iter()
        .find(|(_, root)| root.item.entity.state.weenie_type == 56)
        .unwrap()
        .0;
    let encounters = p
        .content
        .encounters
        .iter()
        .map(|e| (e.source.id, EntityId(1)))
        .collect();
    let mut view = |sources: &_| {
        assets
            .prepare_region_visibility(&p, &encounters, &Default::default(), &items, sources)
            .unwrap()
            .into_iter()
            .find(|v| v.description.object_id == hook)
            .unwrap()
            .description
    };
    let empty = view(&sources);
    let PackLookup::Record(row) = request
        .generation
        .lookup(PackKey {
            namespace: 1,
            id: 93,
        })
        .unwrap()
    else {
        panic!("Round Shield")
    };
    let mut child = sources[&hook].clone();
    child.item.entity.state = bace_content_tools::decode(row.bytes()).unwrap();
    child.item.entity.object_id = 0x8000_0001;
    child.item.placement = Some(ItemPlacementV2::Contained {
        container: hook,
        slot: 0,
        pack_slot: false,
        equipped: 0,
    });
    child.item.persisted_version = 1;
    sources.insert(child.item.entity.object_id, child);
    let full = view(&sources);
    assert_eq!(full.game.name, "Round Shield");
    assert_eq!(full.game.class_id, empty.game.class_id);
    assert_eq!(full.game.options.item_capacity, Some(1));
    assert_eq!(full.game.description_flags & 1, 1);
    assert_eq!(full.game.options.container, None);
    assert_ne!(full.physics.options.setup, empty.physics.options.setup);
    assert!(matches!(
        full.physics.options.movement,
        Some(bace_wire::PhysicsMovement::AnimationFrame(_))
    ));
    sources.remove(&0x8000_0001);
    assert_eq!(view(&sources), empty);
}

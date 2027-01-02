//! ACE-World 0.9.295 authored cumulative thresholds and Give destinations.
use super::*;
use bace_storage_codec::{PackKey, PackLookup};
use std::path::PathBuf;

#[test]
#[ignore = "requires approved DATs and ACE-World 0.9.295"]
fn approved_redeem_templates() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = Arc::new(
        bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap(),
    );
    let dat =
        PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").expect("approved DAT directory"));
    let manifest = crate::region_activation::RegionAssetManifest {
        portal: dat.join("client_portal.dat"),
        cell: dat.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    };
    let mut assets = VerifiedRegionAssets::open(&manifest).unwrap();
    // Install the accepted property mappings before preparing visible rewards.
    // As with other startup fixtures, run this test in a separate process.
    let _world =
        crate::region_activation::startup::load_startup_world_index(&generation, 1).unwrap();
    let mut check = |template: u32, targets: &[u32]| {
        let PackLookup::Record(row) = generation
            .lookup(PackKey {
                namespace: 1,
                id: template.into(),
            })
            .unwrap()
        else {
            panic!("missing source {template}")
        };
        let mut source = bace_content_tools::decode(row.bytes()).unwrap();
        let kind = if source.weenie_type == 38 {
            ItemRewardKind::GemEmote
        } else {
            ItemRewardKind::ToolEmote
        };
        for (i, target) in targets.iter().copied().enumerate() {
            let draw = (i as f64 + 0.5) / targets.len() as f64;
            let (selected, message) = select(&source, draw)
                .unwrap_or_else(|| panic!("rejected source {template} branch {i}"));
            assert_eq!(selected, target);
            assert_eq!(message.is_some(), template == 36897);
            let plan = npc_items::plan(&generation, target, 1, 0, 0.).unwrap();
            let id = EntityId(0x80000001);
            let grant = build(&mut assets, EntityId(1), template, kind, message, plan, id)
                .unwrap_or_else(|e| panic!("reward {target}: {e}"));
            assert_eq!(grant.item.template, target);
            assert_eq!(grant.item.stack, 1);
            assert!(!grant.item.is_container);
            assert_eq!(grant.description.object_id, id.0);
            assert_eq!(grant.frozen.entity.object_id, id.0);
        }
        source.properties.emotes[0].actions[0].delay = 1.;
        assert!(select(&source, 0.01).is_none());
    };
    for (offset, target) in [
        33111, 33058, 33116, 33102, 33126, 33121, 33050, 87555, 33064, 33097, 33053, 41083,
    ]
    .into_iter()
    .enumerate()
    {
        check(41718 + offset as u32, &[target]);
    }
    check(
        36897,
        &[
            34407, 34405, 34406, 34421, 34399, 34404, 34400, 34401, 36922, 34412, 34403, 36909,
            36910, 36913, 36914, 36907, 36916, 36912, 36772, 52398,
        ],
    );
    for egg in [80098, 80099] {
        check(
            egg,
            &[
                35190, 35188, 9539, 35360, 9541, 9540, 6353, 6329, 6055, 6057,
            ],
        );
    }
    let mut quantities = std::collections::BTreeMap::new();
    let mut timed = 0;
    for id in 35189..=46803 {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            continue;
        };
        let source = bace_content_tools::decode(row.bytes()).unwrap();
        if !has_create_item(&source) {
            continue;
        }
        assert!(candidate(&source));
        let (target, amount) =
            create_item(&source, EntityId(1)).unwrap_or_else(|| panic!("rejected creation {id}"));
        let mut plan = npc_items::plan(&generation, target, amount, 0, 0.).unwrap();
        assert_eq!(plan.roots, 1, "source {id}");
        bace_inventory::lifespan::stamp_new(Arc::make_mut(&mut plan.template), 1_800_000_000_000);
        let grant = build(
            &mut assets,
            EntityId(1),
            source.weenie_id,
            ItemRewardKind::UseCreateItem,
            None,
            plan,
            EntityId(0x80000001),
        )
        .unwrap_or_else(|e| panic!("creation {id} -> {target}: {e}"));
        assert_eq!((grant.item.template, grant.item.stack), (target, amount));
        let state = &grant.frozen.entity.state;
        if let Some(life) = bace_inventory::lifespan::Lifespan::from_item(state) {
            timed += 1;
            assert!(life.remaining(1_800_000_000_000) > 0);
        }
        *quantities.entry(amount).or_insert(0) += 1;
    }
    assert_eq!(timed, 37);
    assert_eq!(quantities, [(1, 107), (10, 10), (250, 1), (5000, 3)].into());
}

#[test]
fn use_create_item_validates_quantity_and_rejects_other_gem_effects() {
    use bace_content::Property;
    let mut source = WeenieV1 {
        schema_version: 1,
        weenie_id: 35189,
        class_name: "chicken".into(),
        weenie_type: 38,
        last_modified: None,
        properties: Default::default(),
    };
    source.properties.ints = [(11, 1), (12, 1), (16, 8)]
        .map(|(id, value)| Property { id, value })
        .into();
    source.properties.data_ids.push(Property {
        id: 38,
        value: 35190,
    });
    source
        .properties
        .instance_ids
        .push(Property { id: 31, value: 1 });
    assert!(create_item(&source, EntityId(2)).is_none());
    assert_eq!(create_item(&source, EntityId(1)), Some((35190, 1)));
    for (id, value) in [
        (269, 0),
        (269, -1),
        (349, 50),
        (17, 1),
        (119, 0),
        (280, 100),
        (83, 2048),
    ] {
        source.properties.ints.push(Property { id, value });
        assert!(create_item(&source, EntityId(1)).is_none());
        source.properties.ints.pop();
    }
    source
        .properties
        .data_ids
        .push(Property { id: 28, value: 100 });
    assert!(create_item(&source, EntityId(1)).is_none());
}

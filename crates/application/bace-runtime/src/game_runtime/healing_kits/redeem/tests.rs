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
        let gem = source.weenie_type == 38;
        for (i, target) in targets.iter().copied().enumerate() {
            let draw = (i as f64 + 0.5) / targets.len() as f64;
            let (selected, message) = select(&source, draw)
                .unwrap_or_else(|| panic!("rejected source {template} branch {i}"));
            assert_eq!(selected, target);
            assert_eq!(message.is_some(), template == 36897);
            let plan = npc_items::plan(&generation, target, 1, 0, 0.).unwrap();
            let id = EntityId(0x80000001);
            let grant = build(&mut assets, EntityId(1), template, gem, message, plan, id)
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
}

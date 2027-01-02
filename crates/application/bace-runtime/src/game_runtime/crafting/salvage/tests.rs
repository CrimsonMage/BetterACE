use super::*;

#[test]
fn rejects_duplicate_tool_actor_and_invalid_ids_before_capture() {
    for items in [
        vec![2, 2],
        vec![1],
        vec![0],
        vec![u32::MAX],
        vec![99],
        (3..304).collect(),
    ] {
        assert!(matches!(
            State::new(items).validate_request(1, 99),
            Phase::Failed(_)
        ));
    }
    assert!(matches!(
        State::new(vec![]).validate_request(1, 99),
        Phase::Capture
    ));
    assert!(matches!(
        State::new((10..310).collect()).validate_request(1, 2),
        Phase::Capture
    ));
}

fn input() -> SalvageCommandInput {
    SalvageCommandInput {
        actor_revision: 1,
        operation_id: [1; 16],
        tool: SalvageTool {
            id: 1,
            owner: 2,
            is_ust: true,
            reserved: false,
            revision: 1,
        },
        skills: SalvageSkills {
            salvaging: 200,
            armor: 0,
            weapon: 0,
            magic_item: 0,
            item: 0,
            augmentations: 0,
        },
        items: vec![],
        bag_templates: Arc::new(BTreeMap::new()),
        generated: vec![],
    }
}

fn iron() -> SalvageBag {
    SalvageBag {
        template: 20986,
        material: 61,
        units: 10,
        value: 32,
        raw_workmanship: 6,
        num_items: 2,
    }
}

#[test]
fn cold_preparation_rejects_entire_candidate_on_missing_or_mismatched_bag() {
    let mut item = bace_content::WeenieV1 {
        schema_version: 1,
        weenie_id: 20986,
        class_name: "materialiron".into(),
        weenie_type: 44,
        last_modified: None,
        properties: Default::default(),
    };
    for (id, value) in [(1, 0x4000_0000), (131, 61), (15, 10), (19, 10), (13, 100)] {
        crate::game_inventory::set(&mut item.properties.ints, id, value);
    }
    let dir = tempfile::tempdir().unwrap();
    let built = bace_content_tools::build_world_pack(
        &[item],
        &[],
        dir.path(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let manifest = bace_storage_codec::load_manifest(&built.manifest, Default::default()).unwrap();
    let generation = manifest.open(dir.path(), Default::default()).unwrap();
    let mut input = input();
    let ids = [0x80000001, 0x80000002];
    for invalid in [
        SalvageBag {
            material: 62,
            ..iron()
        },
        SalvageBag {
            template: 21068,
            material: 62,
            ..iron()
        },
    ] {
        assert!(prepare_products(&generation, &mut input, &[iron(), invalid], &ids).is_err());
        assert!(input.generated.is_empty());
    }
    let products = prepare_products(&generation, &mut input, &[iron()], &ids[..1]).unwrap();
    assert_eq!(input.generated[0].structure, Some(10));
    assert_eq!(input.generated[0].unit_value, 32);
    assert_eq!(products[0].template_revision, generation.revision() + 1);
    assert_eq!(products[0].object_id, ids[0]);
    let property = |id| {
        products[0]
            .state
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .value
    };
    assert_eq!(
        (
            property(15),
            property(19),
            property(92),
            property(105),
            property(170)
        ),
        (32, 32, 10, 6, 2)
    );
}

#[test]
#[ignore = "requires accepted full native pack"]
fn salvage_all_material_classes_match_pinned_ace_and_native_pack() {
    let path =
        std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").expect("accepted pack"));
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let bags: Vec<_> = BAG_CLASSES
        .iter()
        .enumerate()
        .filter(|(_, id)| **id != 0)
        .map(|(material, id)| SalvageBag {
            material: material as u32,
            template: *id,
            ..iron()
        })
        .collect();
    assert_eq!(bags.len(), 72);
    let ids: Vec<_> = (0x80000001..=0x80000048).collect();
    let mut input = input();
    let products = prepare_products(&generation, &mut input, &bags, &ids).unwrap();
    assert_eq!(products.len(), 72);
    assert_eq!(input.generated.len(), 72);
}

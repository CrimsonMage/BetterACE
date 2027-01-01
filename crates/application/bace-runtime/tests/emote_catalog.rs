//! Replay the whole ACE-World 0.9.295 emote catalog through native program admission.
//! This measures the input surface. A valid program can still need an unavailable
//! world trigger, player state, durable owner or delivery adapter.
use bace_emotes::{NativeLimits, NativeProgram};
use bace_storage_codec::{PackKey, PackLookup};
use std::{collections::BTreeMap, path::PathBuf};

#[test]
#[ignore = "requires accepted ACE-World 0.9.295 pack in BACE_WORLD_MANIFEST"]
fn emote_sets_and_authored_action_families() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let g = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let mut cursor = Some(PackKey {
        namespace: 0,
        id: u64::MAX,
    });
    let mut categories = BTreeMap::new();
    let mut actions = BTreeMap::new();
    let mut templates = 0;
    let mut failed = Vec::new();
    'scan: loop {
        let batch = g.scan(cursor, 256).unwrap();
        if batch.is_empty() {
            break;
        }
        for (key, value) in batch {
            cursor = Some(key);
            if key.namespace != 1 {
                break 'scan;
            }
            let PackLookup::Record(record) = value else {
                continue;
            };
            let w = bace_content_tools::decode(record.bytes()).unwrap();
            if w.properties.emotes.is_empty() {
                continue;
            }
            templates += 1;
            for set in &w.properties.emotes {
                *categories.entry(set.category).or_insert(0usize) += 1;
                for a in &set.actions {
                    *actions.entry(a.r#type).or_insert(0usize) += 1;
                }
            }
            if let Err(e) = NativeProgram::prepare(w.properties.emotes, NativeLimits::default()) {
                failed.push((w.weenie_id, e));
            }
        }
    }
    eprintln!("Categories {categories:?}\nActions {actions:?}");
    assert_eq!(
        (
            templates,
            categories.values().sum::<usize>(),
            actions.len(),
            actions.values().sum::<usize>()
        ),
        (7723, 71756, 103, 154306)
    );
    assert_eq!(
        (categories[&24], categories[&38], actions[&75]),
        (27, 88, 453)
    );
    assert_eq!(
        (actions[&58], actions[&60], actions[&61], actions[&66]),
        (174, 1, 65, 27)
    );
    assert!(failed.is_empty(), "{failed:?}");
}

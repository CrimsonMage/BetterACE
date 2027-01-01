//! Real ACE-World 0.9.295 scripts on an isolated starter item.
use super::*;
use bace_emotes::{ItemQuestAction, ItemQuestProgram, ItemTrigger};
use bace_storage_codec::{PackKey, PackLookup, PackRecord};

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn wield_and_unwield_commit_exact_quest_with_equipment() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let load = |id| {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing {id}")
        };
        bace_content_tools::decode(row.bytes()).unwrap()
    };
    for id in [
        8152, 22019, 22256, 23308, 23309, 23310, 23311, 25477, 25478, 25479, 25480, 25481, 25702,
        25706, 32703, 32989, 32990, 33012, 33825, 34268, 35309, 35938,
    ] {
        let item = load(id);
        let on = ItemQuestProgram::prepare(&item, ItemTrigger::Wield).unwrap();
        let off = ItemQuestProgram::prepare(&item, ItemTrigger::Unwield).unwrap();
        assert!(
            matches!((on.actions(),off.actions()), ([ItemQuestAction::Stamp(a)],[ItemQuestAction::Erase(b)]) if a==b)
        );
        if (23308..=23311).contains(&id) {
            assert!(on.selected(0.02) && !on.selected(f64::from(0.03f32)));
            assert!(off.selected(0.09) && !off.selected(f64::from(0.1f32)));
        }
    }
    let mut wand = load(12748);
    wand.properties.emotes = load(8152).properties.emotes;
    let record = PackRecord {
        key: PackKey {
            namespace: 1,
            id: 12748,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&wand).unwrap()),
    };
    let fixture = Box::pin(fixture_with_start_area(vec![record], 0)).await;
    replay_wand_changes(fixture, Some("TuskerMask")).await;
}

use super::*;
use bace_content::{QuestRowV1, WorldRecordV1};
use bace_quests::{QuestEligibility, QuestProgress, next_solve};
use bace_storage_codec::{PackManifest, PackRecord, compile_pack};

#[test]
fn restarted_quest_catalog_applies_the_authored_cooldown_to_a_saved_timestamp() {
    let directory = tempfile::tempdir().unwrap();
    let row = WorldRecordV1::Quest(QuestRowV1 {
        id: 1,
        name: "TimedQuest".into(),
        min_delta: 3600,
        max_solves: -1,
        message: None,
        last_modified: "2025-01-01 00:00:00".into(),
    });
    let base = compile_pack(
        directory.path(),
        [Ok(PackRecord {
            key: PackKey {
                namespace: 23,
                id: 1,
            },
            schema: 1,
            value: Some(bace_content_tools::compile_world_record(&row).unwrap()),
        })],
        Default::default(),
    )
    .unwrap();
    let manifest = PackManifest {
        version: 1,
        generation: 1,
        base,
        deltas: vec![],
    };
    let stamp = QuestProgress {
        last_completed_seconds: 1_767_225_600,
        completions: 1,
    };
    for (age, expected) in [
        (3599, QuestEligibility::Wait { seconds: 1 }),
        (3600, QuestEligibility::Ready),
    ] {
        let reopened = manifest.open(directory.path(), Default::default()).unwrap();
        let mut reports = std::collections::BTreeMap::new();
        let quests = load_quest_definitions(&reopened, &mut reports).unwrap();
        assert_eq!(reports["timedquest"].min_delta, 3600);
        assert_eq!(quests.len(), 1);
        assert_eq!(quests[0].0, "TimedQuest");
        assert_eq!(
            next_solve(
                Some(&quests[0].1),
                Some(&stamp),
                stamp.last_completed_seconds + age,
                1.0
            ),
            Ok(expected),
        );
    }
}

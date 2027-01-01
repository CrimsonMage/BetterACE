//! A script can erase several flags then set one of those same keys again.
use bace_quests::{QuestMutation::*, QuestRegistry, QuestRegistryError};

#[test]
fn preview_preserves_hidden_capacity_and_orders_repeated_keys() {
    let mut live = QuestRegistry::new(2).unwrap();
    for key in ["Other", "Red"] {
        let change = live.propose(key, Stamp, None, 100).unwrap();
        live.adopt(change).unwrap();
    }
    let mut preview = live.preview_keys(["Red", "Blue", "RED"]).unwrap();
    assert_eq!(preview.revision(), 2);
    assert_eq!(
        preview.propose("Blue", Stamp, None, 110),
        Err(QuestRegistryError::Capacity)
    );
    let clear = preview.propose("RED", Erase, None, 110).unwrap();
    preview.adopt(clear.clone()).unwrap();
    let restamp = preview.propose("Red", Stamp, None, 111).unwrap();
    assert_eq!(restamp.before, None);
    assert_eq!(restamp.before_revision, 3);
    assert_eq!(live.get("red").unwrap().last_completed_seconds, 100);
    assert_eq!(
        live.adopt(restamp.clone()),
        Err(QuestRegistryError::Conflict)
    );
    live.adopt(clear).unwrap();
    live.adopt(restamp).unwrap();
    assert_eq!(live.get("red").unwrap().last_completed_seconds, 111);
    assert_eq!(live.get("Other").unwrap().last_completed_seconds, 100);
}

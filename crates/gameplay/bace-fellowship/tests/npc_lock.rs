//! ACE 47edade3 Entity/Fellowship.cs UpdateLock and recruitment (600 seconds).
use bace_fellowship::{Fellowship, FellowshipError};
use bace_types::EntityId;

#[test]
fn named_relocks_update_sequence_and_start_a_fresh_departure_window() {
    let (leader, member, other) = (EntityId(1), EntityId(2), EntityId(3));
    let mut group = Fellowship::new(1, "Team".into(), leader, false).unwrap();
    group.join(member).unwrap();
    group.change_openness(leader, true).unwrap();
    group
        .lock_from_emote(member, Some("Quest".into()), 100)
        .unwrap();
    assert!(group.locked() && !group.open());
    assert_eq!(
        group.can_recruit(leader, other, 101),
        Err(FellowshipError::Locked)
    );
    group.remove(member, false, 102, None).unwrap();
    assert_eq!(group.can_recruit(leader, member, 702), Ok(()));
    assert_eq!(
        group.can_recruit(leader, member, 703),
        Err(FellowshipError::Locked)
    );
    group
        .lock_from_emote(leader, Some("Quest".into()), 704)
        .unwrap();
    assert_eq!(group.departed().count(), 0);
    group
        .lock_from_emote(leader, Some("  ".into()), 705)
        .unwrap();
    assert_eq!(
        group.locks(),
        &[("Quest".into(), 704, 2), ("Undefined".into(), 705, 1)]
    );
    let before = group.clone();
    assert_eq!(
        group.lock_from_emote(member, None, 706),
        Err(FellowshipError::NotMember)
    );
    assert_eq!(group, before);
}

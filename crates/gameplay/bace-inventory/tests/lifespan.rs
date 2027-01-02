//! Hand-evaluated ACE 47edade3 reference vectors for WorldObject_Tick.cs
//! (GetRemainingLifespan, IsLifespanSpent) and WorldObject.cs (new vs restore).
use bace_content::{Property, WeenieV1};
use bace_inventory::lifespan::{Lifespan, stamp_new};
fn item(ints: &[(u32, i32)]) -> WeenieV1 {
    let mut item = WeenieV1 {
        schema_version: 1,
        weenie_id: 7000,
        class_name: "timer".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    item.properties.ints = ints
        .iter()
        .map(|&(id, value)| Property { id, value })
        .collect();
    item
}

#[test]
fn absolute_expiry_counts_offline_time_and_truncates_before_testing_zero() {
    let original = item(&[(98, 1_700_000_000), (267, 60), (268, 12345)]);
    let life = Lifespan::from_item(&original).unwrap();
    assert_eq!(life.due_millis(), 1_700_000_059_001);
    for (utc, remaining, spent) in [
        (1_699_999_998_000, 62, false),
        (1_700_000_000_000, 60, false),
        (1_700_000_059_000, 1, false),
        (1_700_000_059_001, 0, true),
        (1_700_000_060_000, 0, true),
        (1_700_000_060_999, 0, true),
        (1_700_000_061_000, -1, true),
        (1_700_086_400_000, -86_340, true),
    ] {
        assert_eq!((life.remaining(utc), life.spent(utc)), (remaining, spent));
    }
    assert_eq!(life.remaining(u64::MAX), i32::MIN);
}

#[test]
fn only_explicit_lifespan_expires_and_missing_creation_means_epoch() {
    assert_eq!(
        Lifespan::from_item(&item(&[(98, 100), (268, 0), (363, 1)])),
        None
    );
    assert_eq!(
        Lifespan::from_item(&item(&[(267, 90)]))
            .unwrap()
            .remaining(10_000),
        80
    );
    for duration in [-5, 0] {
        let life = Lifespan::from_item(&item(&[(98, 100), (267, duration)])).unwrap();
        assert!(life.spent(100_000));
    }
}

#[test]
fn new_creation_stamps_seconds_without_caching_appraisal_values() {
    let mut fresh = item(&[(98, 1), (267, 45), (268, 77), (363, 9)]);
    stamp_new(&mut fresh, 1_700_000_000_999);
    let restored = fresh.clone();
    assert_eq!(restored, item(&[(98, 1_700_000_000), (267, 45), (363, 9)]));
    assert_eq!(
        Lifespan::from_item(&restored)
            .unwrap()
            .remaining(1_700_000_020_001),
        24
    );
    let mut blank = item(&[]);
    stamp_new(&mut blank, 55_124);
    assert_eq!(blank, item(&[(98, 55)]));
}

#[test]
fn ground_rot_uses_elapsed_time_and_does_not_replace_lifespan() {
    use bace_inventory::lifespan::GroundRot::{self, *};
    let pulse = |id, source: &WeenieV1, linked, open| {
        GroundRot::heartbeat(id, source, linked, open, std::time::Duration::from_secs(5))
    };
    let dynamic = 0x8000_0000;
    assert_eq!(pulse(dynamic, &item(&[]), false, false), Remaining(300.));
    for (start, open, expected) in [
        (-1., false, Disabled),
        (0., false, Due),
        (-2., false, Due),
        (4., true, AwaitingClose),
        (5., false, Due),
        (5.5, false, Remaining(0.5)),
    ] {
        let mut source = item(&[]);
        source.properties.floats.push(Property {
            id: 44,
            value: start,
        });
        assert_eq!(pulse(dynamic, &source, false, open), expected);
        assert_eq!(pulse(dynamic, &source, true, open), Disabled);
        for id in [0x7fff_ffff, u32::MAX] {
            assert_eq!(pulse(id, &source, false, open), Disabled);
        }
        source.properties.ints.push(Property { id: 267, value: 60 });
        assert_eq!(pulse(dynamic, &source, false, open), Disabled);
    }
}

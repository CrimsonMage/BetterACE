use super::*;

#[test]
fn gdle_switch_requires_both_the_last_action_and_reset_interval_to_finish() {
    // GDLE Switch::Activate first checks outstanding actions, then compares
    // the reset deadline inclusively. Instant switches never stamp motion.
    let initial = SwitchAuthority::default();
    let moving = initial.activated(4, 20, 31).unwrap();
    assert_eq!(moving.animation_sequence(), 1);
    assert!(moving.activated(24, 0, 1).is_none());
    let resetting = moving.activated(35, 60, 5).unwrap();
    assert_eq!(resetting.animation_sequence(), 2);
    assert!(resetting.activated(94, 0, 1).is_none());
    let instant = resetting.activated(95, 0, 0).unwrap();
    assert_eq!(instant.animation_sequence(), 2);
    assert_eq!(instant.activated(95, 0, 0), Some(instant));
}

//! Golden cases derived from ACE 47edade3 ContractTracker.Init and
//! CheckAndSetStage, including progress precedence and repeat expiry.
use bace_quests::{ContractFlags, QuestDefinition, QuestProgress};

#[test]
fn counters_timer_completed_and_repeat_precedence() {
    let flags = ContractFlags {
        started: "S".into(),
        stamped: "X".into(),
        timer: "T".into(),
        progress: "P".into(),
        finished: "F".into(),
        repeat: "R".into(),
    };
    assert!(flags.monitors("X"));
    assert!(!flags.monitors("Y"));
    let view = |active: &str, now, completions| {
        flags
            .evaluate(
                now,
                1.,
                |name| {
                    active.contains(name).then_some(QuestProgress {
                        last_completed_seconds: 100,
                        completions,
                    })
                },
                |name| Some(QuestDefinition::new(name, 60, -1)),
            )
            .unwrap()
    };
    for (active, stage) in [
        ("", 1),
        ("X", 2),
        ("S", 2),
        ("T", 2),
        ("TP", 10),
        ("TPF", 3),
        ("R", 3),
        ("TPFR", 3),
    ] {
        let at_start = view(active, 100, 6);
        assert_eq!(at_start.stage, stage);
        assert_eq!(
            at_start.time_when_done,
            if active.contains('T') { 60. } else { 0. }
        );
        assert_eq!(
            at_start.time_when_repeats,
            if active.contains('R') { 60. } else { 0. }
        );
    }
    assert_eq!(view("TPFR", 160, 6).stage, 10);
    assert_eq!(view("PFR", 160, 0).stage, 2);
    assert_eq!(view("FR", 160, 1).stage, 1);
    assert_eq!(view("FR", 160, 1).time_when_repeats, -922337203685.4775);
    assert_eq!(
        flags
            .evaluate(
                160,
                1.,
                |name| (name == "R").then_some(QuestProgress {
                    last_completed_seconds: 0,
                    completions: 1
                }),
                |_| None
            )
            .unwrap()
            .time_when_repeats,
        922337203685.4775
    );
}

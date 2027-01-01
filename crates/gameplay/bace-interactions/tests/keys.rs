//! ACE 47edade3 Lock.cs and WorldObject.StructureUnitValue, compiled by
//! oracle/keys.py. Key.cs admission and Door.cs normalization are separate.
use bace_interactions::{
    KeyCharge, KeyState, KeyTarget, KeyUnlock, KeyUseError as Error, LockState, plan_key_unlock,
};

fn code(s: &str) -> Option<&str> {
    (s != "-").then_some(s)
}

#[test]
fn compiled_ace_lock_results_and_key_charges() {
    let fixture = include_str!("fixtures/ace_keys.txt");
    let mut count = 0;
    for line in fixture.lines().filter(|line| !line.starts_with('#')) {
        let f: Vec<_> = line.split('|').collect();
        assert_eq!(f.len(), 16);
        let lock = LockState {
            code: code(f[1]),
            open: f[2] == "1",
            locked: f[3] == "1",
        };
        let target = match f[0] {
            "door" => KeyTarget::Door(lock),
            "chest" => KeyTarget::Chest(lock),
            _ => panic!("unexpected lock type"),
        };
        let key = KeyState {
            code: code(f[4]),
            opens_any_lock: f[5] == "1",
            unlimited_use: f[6] == "1",
            structure: code(f[7]).map(|s| s.parse().unwrap()),
            value: f[8].parse().unwrap(),
            template_value: code(f[9]).map(|s| s.parse().unwrap()),
            max_structure: code(f[10]).map(|s| s.parse().unwrap()),
            template_max_structure: code(f[10]).map(|s| s.parse().unwrap()),
        };
        let expected = match f[11] {
            "UnlockSuccess" => {
                assert_eq!(f[12], "False");
                let charge = if f[15] == "True" {
                    assert_eq!(f[13], "0");
                    KeyCharge::ConsumeOne
                } else if f[13].is_empty() || f[13] == f[7] {
                    assert_eq!(f[8], f[14]);
                    KeyCharge::Unchanged
                } else {
                    KeyCharge::Update {
                        structure: f[13].parse().unwrap(),
                        value: f[14].parse().unwrap(),
                    }
                };
                Ok(KeyUnlock {
                    charge,
                    record_chest_unlocker: f[0] == "chest",
                })
            }
            "Open" => Err(Error::Open),
            "IncorrectKey" => Err(Error::IncorrectKey),
            "AlreadyUnlocked" => Err(Error::AlreadyUnlocked),
            _ => panic!("unexpected ACE result"),
        };
        if key.opens_any_lock && lock.code.is_none() {
            // Pinned LockHelper rejects this row before checking IsOpen.
            // BetterACE intentionally checks the open state of uncoded locks.
            assert_eq!(expected, Err(Error::IncorrectKey));
            assert_eq!(plan_key_unlock(key, target), Err(Error::Open));
        } else {
            assert_eq!(plan_key_unlock(key, target), expected, "{line}");
        }
        count += 1;
    }
    assert_eq!(count, 21);
}

fn key(code: &str) -> KeyState<'_> {
    KeyState {
        code: Some(code),
        opens_any_lock: false,
        unlimited_use: false,
        structure: Some(25),
        max_structure: Some(25),
        value: 0,
        template_value: Some(0),
        template_max_structure: Some(25),
    }
}

#[test]
fn casino_keyrings_last_for_25_matching_chests_and_do_not_open_the_other_kind() {
    // Accepted Grand Casino Golden Keyrings 30255–30257, 37620–37622
    // open 38942. Exquisite Keyring 52034 opens 52032.
    let codes = ["grandcasinokey", "exquisitekey"];
    let chest = |code| {
        KeyTarget::Chest(LockState {
            code: Some(code),
            open: false,
            locked: true,
        })
    };
    for (i, code) in codes.iter().enumerate() {
        let mut ring = key(code);
        for remaining in (0..25).rev() {
            assert_eq!(
                plan_key_unlock(ring, chest(codes[1 - i])),
                Err(Error::IncorrectKey)
            );
            let plan = plan_key_unlock(ring, chest(code)).unwrap();
            assert!(plan.record_chest_unlocker);
            if remaining == 0 {
                assert_eq!(plan.charge, KeyCharge::ConsumeOne);
            } else {
                assert_eq!(
                    plan.charge,
                    KeyCharge::Update {
                        structure: remaining,
                        value: 0
                    }
                );
                ring.structure = Some(remaining);
            }
        }
    }
}

#[test]
fn invalid_targets_and_corrupt_charge_data_do_not_produce_an_unlock() {
    let key = key("foo");
    let lock = LockState {
        code: Some("foo"),
        open: false,
        locked: true,
    };
    for bad in [
        KeyState {
            structure: Some(0),
            ..key
        },
        KeyState {
            structure: Some(26),
            ..key
        },
        KeyState {
            structure: Some(65536),
            max_structure: None,
            ..key
        },
        KeyState {
            template_max_structure: Some(0),
            ..key
        },
    ] {
        assert_eq!(
            plan_key_unlock(bad, KeyTarget::Door(lock)),
            Err(Error::CannotUseItem)
        );
    }
    let master = KeyState {
        opens_any_lock: true,
        ..key
    };
    // Door.SetEphemeralValues normalizes an absent LockCode to an empty string.
    for code in [None, Some("")] {
        assert_eq!(
            plan_key_unlock(key, KeyTarget::Door(LockState { code, ..lock })),
            Err(Error::CannotLockOrUnlock)
        );
    }
    assert_eq!(
        plan_key_unlock(master, KeyTarget::Other),
        Err(Error::CannotLockOrUnlock)
    );
}

#[test]
fn rare_skeleton_key_unlocks_coded_or_uncoded_locks_once_without_relocking() {
    let rare = KeyState {
        code: None,
        opens_any_lock: true,
        structure: Some(1),
        max_structure: Some(1),
        template_max_structure: Some(1),
        ..key("")
    };
    for code in [None, Some(""), Some("exquisitekey")] {
        for target in [KeyTarget::Door, KeyTarget::Chest] {
            let lock = LockState {
                code,
                locked: true,
                open: false,
            };
            assert_eq!(
                plan_key_unlock(rare, target(lock)).unwrap().charge,
                KeyCharge::ConsumeOne
            );
            assert_eq!(
                plan_key_unlock(rare, target(LockState { open: true, ..lock })),
                Err(Error::Open)
            );
            assert_eq!(
                plan_key_unlock(
                    rare,
                    target(LockState {
                        locked: false,
                        ..lock
                    })
                ),
                Err(Error::AlreadyUnlocked)
            );
        }
    }
}

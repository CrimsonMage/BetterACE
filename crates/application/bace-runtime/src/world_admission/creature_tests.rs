use super::*;
use bace_dat::{AnimationSegment, CombatManeuver, DatArchive};

#[test]
fn weapon_selection_keeps_required_errors_and_unreviewed_tables_strict() {
    let weapon = CombatManeuver {
        style: 0x8000_003e,
        attack_height: 2,
        attack_type: 1,
        min_skill_level: 0,
        motion: 0x1000_0124,
    };
    let hand = CombatManeuver {
        style: 0x8000_003c,
        ..weapon
    };
    let mut table = CombatManeuverTable {
        id: 0x3000_000c,
        maneuvers: vec![weapon, hand],
    };
    let mut motions = MotionTable {
        id: 0x0900_0001,
        default_style: hand.style,
        style_defaults: BTreeMap::from([(hand.style, 0x4100_0003), (weapon.style, 0x4100_0003)]),
        cycles: BTreeMap::new(),
        modifiers: BTreeMap::new(),
        links: BTreeMap::from([
            (0x003c_0003, BTreeMap::new()),
            (0x003e_0003, BTreeMap::new()),
        ]),
    };
    retain_creature_maneuvers(&mut table, &motions);
    assert_eq!(table.maneuvers, [weapon, hand]);
    motions.id = 0x0900_000a;
    retain_creature_maneuvers(&mut table, &motions);
    assert_eq!(table.maneuvers, [hand]);
    assert!(prepare_combat_maneuvers(&table, &motions, &BTreeMap::new()).is_err());

    // A real fallback link requires its animation, even for a weapon stance.
    table.maneuvers = vec![weapon];
    motions.links.insert(
        0x003e_0000,
        BTreeMap::from([(
            weapon.motion,
            MotionData {
                bitfield: 0,
                flags: 0,
                animations: vec![AnimationSegment {
                    animation_id: 0x0300_0001,
                    low_frame: 0,
                    high_frame: -1,
                    framerate: 30.0,
                }],
                velocity: None,
                omega: None,
            },
        )]),
    );
    retain_creature_maneuvers(&mut table, &motions);
    assert_eq!(table.maneuvers, [weapon]);
    assert_eq!(
        prepare_combat_maneuvers(&table, &motions, &BTreeMap::new()).unwrap_err(),
        "missing animation 03000001"
    );
}

#[test]
#[ignore = "requires approved BACE_DAT_DIRECTORY"]
fn outdoor_creatures_keep_real_weapon_and_hand_attacks() {
    let root = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let mut dat = DatArchive::open_verified(
        root.join("client_portal.dat"),
        "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4",
    )
    .unwrap();
    for (motion, cmt, expected) in [
        (0x0900_000a, 0x3000_000c, 90),
        (0x0900_0017, 0x3000_0000, 89),
        (0x0900_0025, 0x3000_0000, 42),
        (0x0900_0068, 0x3000_0019, 90),
        (0x0900_008f, 0x3000_0000, 90),
        (0x0900_0093, 0x3000_0028, 90),
    ] {
        let motions = MotionTable::decode(&dat.read(motion).unwrap()).unwrap();
        let mut table = CombatManeuverTable::decode(&dat.read(cmt).unwrap()).unwrap();
        assert_eq!(table.maneuvers.len(), 102);
        let mut animations = BTreeMap::new();
        for segment in motions
            .links
            .values()
            .flat_map(|links| links.values())
            .flat_map(|data| &data.animations)
        {
            let id = segment.animation_id;
            animations
                .entry(id)
                .or_insert_with(|| Animation::decode(&dat.read(id).unwrap()).unwrap());
        }
        retain_creature_maneuvers(&mut table, &motions);
        let rows = prepare_combat_maneuvers(&table, &motions, &animations).unwrap();
        assert_eq!(rows.len(), expected, "motion table {motion:#x}");
        assert_eq!(
            rows.iter().filter(|row| row.style == 0x8000_003c).count(),
            9
        );
        assert!(
            rows.iter()
                .any(|row| row.style == 0x8000_003e && !row.hooks.is_empty())
        );
    }
}

#[test]
#[ignore = "requires approved BACE_DAT_DIRECTORY"]
fn mite_walk_and_run_require_the_real_hand_combat_cycles() {
    let root = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let mut dat = DatArchive::open_verified(
        root.join("client_portal.dat"),
        "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4",
    )
    .unwrap();
    let mut table = MotionTable::decode(&dat.read(0x0900_000b).unwrap()).unwrap();
    assert_eq!(table.default_style, 0x8000_003d);
    let style = npc_locomotion_style(&table);
    assert_eq!(style, 0x8000_003c);
    let mut animations = BTreeMap::new();
    for cycle in table.cycles.values() {
        for segment in &cycle.animations {
            let id = segment.animation_id;
            animations
                .entry(id)
                .or_insert_with(|| Animation::decode(&dat.read(id).unwrap()).unwrap());
        }
    }
    assert!(prepare_animated_locomotion(&table, table.default_style, &animations, 1.).is_err());
    let movement = prepare_npc_animated_locomotion(&table, style, &animations, 1.).unwrap();
    assert_eq!(movement.profile.style, style);
    assert!((movement.server_run_speed() - 3.75).abs() < 0.0001);
    for key in [0x003c_0005, 0x003c_0007] {
        let cycle = table.cycles.remove(&key).unwrap();
        assert!(prepare_npc_animated_locomotion(&table, style, &animations, 1.).is_err());
        table.cycles.insert(key, cycle);
    }
    table.id = 0x0900_0001;
    assert_eq!(npc_locomotion_style(&table), table.default_style);
}

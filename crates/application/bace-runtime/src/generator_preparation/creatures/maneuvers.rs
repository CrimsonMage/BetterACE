//! ACE 47edade3 Monster_Melee.GetCombatManeuver lines 185–200 and 281–309
//! checks the creature's own stance/Ready links after selecting a CMT row.
//! Resolve that row before preparing hooks, keeping its attack type and order.
use bace_dat::{CombatManeuverTable, MotionTable};
use std::borrow::Cow;

pub(super) fn resolve<'a>(
    table: &'a CombatManeuverTable,
    motions: &MotionTable,
) -> Cow<'a, CombatManeuverTable> {
    if table.maneuvers.len() > 4096
        || !matches!(
            (motions.id, table.id),
            (0x0900_000a, 0x3000_000c)
                | (0x0900_0017, 0x3000_0000)
                | (0x0900_008f, 0x3000_0000)
                | (0x0900_0093, 0x3000_0028)
                | (0x0900_00f5, 0x3000_0000)
                | (0x0900_019b, 0x3000_0004)
                | (0x0900_01d1, 0x3000_000d)
        )
    {
        return Cow::Borrowed(table);
    }
    let mut resolved = table.clone();
    resolved.maneuvers.retain_mut(|row| {
        let key = row.style.wrapping_shl(16) | 3; // Ready
        if let Some(links) = motions.links.get(&key) {
            if links.contains_key(&row.motion) {
                return true;
            }
            if let Some(replacement) = reduced(row.motion)
                && links.contains_key(&replacement)
            {
                row.motion = replacement;
                return true;
            }
        }
        // These bodies lack a weapon stance or one offhand maneuver.
        // ACE returns null for it. Keep required hand links strict.
        !matches!(
            (motions.id, row.style, row.motion),
            (0x0900_00f5, 0x8000_0046, _)
                | (0x0900_019b, 0x8000_003e, _)
                | (0x0900_0017, 0x8000_0046, 0x1000_017c)
        )
    });
    Cow::Owned(resolved)
}

// ACE.Entity/Enum/MotionCommand.cs ReduceMultiStrike and ReduceSubsequent.
// The three thrust commands have a different height order from slash.
fn reduced(command: u32) -> Option<u32> {
    match command {
        0x1000_0065..=0x1000_006a => Some(0x1000_0062 + (command - 0x1000_0065) % 3),
        0x1000_0186..=0x1000_018e => Some(0x1000_0062 + (command - 0x1000_0186) % 3),
        0x1000_011f..=0x1000_0124 | 0x1000_0179..=0x1000_017e => {
            Some(0x1000_005d - (command - 0x1000_011f) % 3)
        }
        0x1000_0125..=0x1000_012a | 0x1000_017f..=0x1000_0184 => {
            Some([0x1000_0059, 0x1000_0058, 0x1000_005a][((command - 0x1000_0125) % 3) as usize])
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_dat::{CombatManeuver, MotionData};
    use std::collections::BTreeMap;

    #[test]
    fn ace_motion_commands_preserve_height_and_reduce_offhand_to_main() {
        // ACE.Entity MotionCommand.ReduceMultiStrike and ReduceSubsequent.
        for (command, fallback) in [
            (0x1000_011f, 0x1000_005d), // double slash low
            (0x1000_0123, 0x1000_005c), // triple slash medium
            (0x1000_017b, 0x1000_005b), // offhand double slash high
            (0x1000_0125, 0x1000_0059), // double thrust low
            (0x1000_0129, 0x1000_0058), // triple thrust medium
            (0x1000_0184, 0x1000_005a), // offhand triple thrust high
            (0x1000_0065, 0x1000_0062), // AttackHigh2
            (0x1000_0069, 0x1000_0063), // AttackMed3
            (0x1000_018e, 0x1000_0064), // AttackLow6
        ] {
            assert_eq!(reduced(command), Some(fallback));
        }
        for motion in [0x1000_0064, 0x1000_006b, 0x1000_0185, 0x1000_018f] {
            assert_eq!(reduced(motion), None);
        }
    }

    #[test]
    fn reduction_requires_same_stance_ready_link_and_preserves_existing_commands() {
        let attack = CombatManeuver {
            style: 0x8000_003c,
            attack_height: 2,
            attack_type: 1,
            min_skill_level: 17,
            motion: 0x1000_0066,
        };
        let table = CombatManeuverTable {
            id: 0x3000_0004,
            maneuvers: vec![attack],
        };
        let link = MotionData {
            bitfield: 0,
            flags: 0,
            animations: vec![],
            velocity: None,
            omega: None,
        };
        let fallback = 0x1000_0063;
        let mut motions = MotionTable {
            id: 0x0900_019b,
            default_style: attack.style,
            style_defaults: BTreeMap::from([(attack.style, 0x4100_0003)]),
            cycles: BTreeMap::new(),
            modifiers: BTreeMap::new(),
            links: BTreeMap::from([(0x003d_0003, BTreeMap::from([(fallback, link.clone())]))]),
        };
        assert_eq!(resolve(&table, &motions).maneuvers, [attack]);
        motions
            .links
            .insert(0x003c_0003, BTreeMap::from([(fallback, link.clone())]));
        assert_eq!(
            resolve(&table, &motions).maneuvers,
            [CombatManeuver {
                motion: fallback,
                ..attack
            }]
        );
        motions
            .links
            .get_mut(&0x003c_0003)
            .unwrap()
            .insert(attack.motion, link);
        assert_eq!(resolve(&table, &motions).maneuvers, [attack]);
    }
}

//! /config names and groups from PlayerCommands.translateOptions and
//! ACE.Entity/Enum/CharacterOption(s1,s2) at 47edade3, AGPL-3.0-only.
//! Player text is a lookup key, never an arbitrary option mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerOption {
    pub name: &'static str,
    pub group: u8,
    pub mask: u32,
}

/// Preserve source category and listing order even when option bits interleave.
const SETTINGS: &[(&str, &[PlayerOption])] = &[
    (
        "Common settings:",
        &[
            setting("ConfirmVolatileRareUse", 2, 0x00040000),
            setting("MainPackPreferred", 2, 0x00004000),
            setting("SalvageMultiple", 2, 0x00000080),
            setting("SideBySideVitals", 1, 0x00200000),
            setting("UseCraftSuccessDialog", 1, 0x80000000),
        ],
    ),
    (
        "Interaction settings:",
        &[
            setting("AcceptLootPermits", 1, 0x00080000),
            setting("AllowGive", 1, 0x00000040),
            setting("AppearOffline", 2, 0x00001000),
            setting("AutoAcceptFellowRequest", 1, 0x20000000),
            setting("DragItemOnPlayerOpensSecureTrade", 1, 0x04000000),
            setting("FellowshipShareLoot", 1, 0x00100000),
            setting("FellowshipShareXP", 1, 0x00040000),
            setting("IgnoreAllegianceRequests", 1, 0x00000004),
            setting("IgnoreFellowshipRequests", 1, 0x00000008),
            setting("IgnoreTradeRequests", 1, 0x00020000),
            setting("UseDeception", 1, 0x00000200),
        ],
    ),
    (
        "UI settings:",
        &[
            setting("CoordinatesOnRadar", 1, 0x00400000),
            setting("DisableDistanceFog", 2, 0x00200000),
            setting("DisableHouseRestrictionEffects", 1, 0x02000000),
            setting("DisableMostWeatherEffects", 1, 0x00010000),
            setting("FilterLanguage", 2, 0x00020000),
            setting("LockUI", 2, 0x01000000),
            setting("PersistentAtDay", 2, 0x00000001),
            setting("ShowCloak", 2, 0x00800000),
            setting("ShowHelm", 2, 0x00100000),
            setting("ShowTooltips", 1, 0x00000100),
            setting("SpellDuration", 1, 0x00800000),
            setting("TimeStamp", 2, 0x00000040),
            setting("ToggleRun", 1, 0x00000400),
            setting("UseMouseTurning", 2, 0x00400000),
        ],
    ),
    (
        "Chat settings:",
        &[
            setting("HearAllegianceChat", 1, 0x40000000),
            setting("HearGeneralChat", 2, 0x00000100),
            setting("HearLFGChat", 2, 0x00000400),
            setting("HearRoleplayChat", 2, 0x00000800),
            setting("HearSocietyChat", 2, 0x00080000),
            setting("HearTradeChat", 2, 0x00000200),
            setting("HearPKDeaths", 2, 0x02000000),
            setting("StayInChatMode", 1, 0x00000800),
        ],
    ),
    (
        "Combat settings:",
        &[
            setting("AdvancedCombatUI", 1, 0x00001000),
            setting("AutoRepeatAttack", 1, 0x00000002),
            setting("AutoTarget", 1, 0x00002000),
            setting("LeadMissileTargets", 2, 0x00008000),
            setting("UseChargeAttack", 1, 0x10000000),
            setting("UseFastMissiles", 2, 0x00010000),
            setting("ViewCombatTarget", 1, 0x00000080),
            setting("VividTargetingIndicator", 1, 0x00008000),
        ],
    ),
    (
        "Character display settings:",
        &[
            setting("DisplayAge", 2, 0x00000020),
            setting("DisplayAllegianceLogonNotifications", 1, 0x08000000),
            setting("DisplayChessRank", 2, 0x00000004),
            setting("DisplayDateOfBirth", 2, 0x00000002),
            setting("DisplayFishingSkill", 2, 0x00000008),
            setting("DisplayNumberCharacterTitles", 2, 0x00002000),
            setting("DisplayNumberDeaths", 2, 0x00000010),
        ],
    ),
];
const fn setting(name: &'static str, group: u8, mask: u32) -> PlayerOption {
    PlayerOption { name, group, mask }
}

pub fn lookup(name: &str) -> Option<PlayerOption> {
    SETTINGS
        .iter()
        .flat_map(|(_, entries)| *entries)
        .find(|entry| entry.name.eq_ignore_ascii_case(name))
        .copied()
}

pub fn list() -> Vec<String> {
    SETTINGS
        .iter()
        .map(|(heading, entries)| {
            let names = entries.iter().map(|entry| entry.name).collect::<Vec<_>>();
            format!("{heading}\n{}", names.join(", "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_config_aliases_are_unique_and_never_accept_user_selected_masks() {
        let mut seen = std::collections::BTreeSet::new();
        let lines = list();
        assert_eq!(lines.len(), 6);
        assert_eq!(
            lines[0],
            "Common settings:\nConfirmVolatileRareUse, MainPackPreferred, SalvageMultiple, SideBySideVitals, UseCraftSuccessDialog"
        );
        for line in lines {
            for name in line.split_once('\n').unwrap().1.split(", ") {
                let alias = lookup(&name.to_ascii_lowercase()).unwrap();
                assert!(seen.insert((alias.group, alias.mask)));
                assert!(alias.mask.is_power_of_two());
            }
        }
        assert_eq!(seen.len(), 53);
        assert_eq!(lookup("AllowGive"), Some(setting("AllowGive", 1, 0x40)));
        assert_eq!(
            lookup("HEARPKDEATHS"),
            Some(setting("HearPKDeaths", 2, 0x02000000))
        );
        assert_eq!(
            lookup("HearRoleplayChat"),
            Some(setting("HearRoleplayChat", 2, 0x800))
        );
        for key in ["2", "0xffffffff", "ignore", ""] {
            assert!(lookup(key).is_none());
        }
    }
}

//! Pinned ACE Network/Structure/{WeaponProfile,AppraiseInfo}.cs and
//! Network/Enum/WeaponMask.cs. Never replace a rolled item with its WCID.
use super::{AppraisalProfile, AppraisalWeapon, float, int};
use bace_content::WeenieV1;
use bace_simulation::WeaponAppraisalModifiers as Mods;

pub(super) fn applies(source: &WeenieV1) -> bool {
    matches!(source.weenie_type, 3..=6 | 35)
        || source.weenie_type != 2 && int(source, 44).is_some()
        || float(source, 29).is_some()
}

pub(super) fn project(
    profile: &mut AppraisalProfile,
    source: &WeenieV1,
    item: Mods,
    mut wielder: Mods,
) {
    if int(source, 36).unwrap_or_default() >= 9999 {
        wielder = Mods::default();
    }
    let ammo = source.weenie_type == 5;
    let defense = if ammo {
        0.
    } else {
        item.defense + wielder.defense
    };
    // Defense is a double in the property table, outside WeaponProfile.
    if let Some((_, base)) = profile.doubles.iter_mut().find(|(id, _)| *id == 29) {
        *base += f64::from(defense);
    }
    let caster = source.weenie_type == 35;
    if !(matches!(source.weenie_type, 3..=6 | 35)
        || source.weenie_type != 2 && int(source, 44).is_some())
    {
        return;
    }
    let mut highlight = 0;
    let mut color = 0;
    let mut mark = |bit, changed: bool, beneficial: bool| {
        if changed {
            highlight |= bit;
        }
        if beneficial {
            color |= bit;
        }
    };
    mark(2u16, defense != 0., defense > 0.);
    if !caster {
        let ranged = matches!(int(source, 46), Some(0x10 | 0x20 | 0x80 | 0x400));
        let offense = if ammo || ranged {
            0.
        } else {
            item.offense + wielder.offense
        };
        let speed = item.time.saturating_add(wielder.time);
        // ACE show_ammo_buff defaults to false.
        let damage = item
            .damage
            .saturating_add(if ammo { 0 } else { wielder.damage });
        let variance = item.variance * wielder.variance;
        let multiplier = item.damage_mod + wielder.damage_mod;
        mark(1, offense != 0., offense > 0.);
        mark(4, speed != 0, !ammo && speed < 0);
        mark(8, damage != 0, !ammo && damage > 0);
        mark(16, variance != 1., !ammo && variance < 1.);
        mark(32, multiplier != 0., !ammo && multiplier > 0.);
        // ACE's float-returning getters operate on double base qualities
        // before one f32 narrowing. The wire then widens those values to f64.
        let narrow = |v: f64| f64::from(v as f32);
        let nonnegative =
            |key, bonus| int(source, key).unwrap_or(0).saturating_add(bonus).max(0) as u32;
        profile.weapon = Some(AppraisalWeapon {
            damage_type: int(source, 45).unwrap_or(0) as u32,
            time: nonnegative(49, speed),
            skill: int(source, 48).unwrap_or(0) as u32,
            damage: nonnegative(44, damage),
            variance: narrow(float(source, 22).unwrap_or(0.) * f64::from(variance)),
            damage_modifier: narrow(float(source, 63).unwrap_or(1.) + f64::from(multiplier)),
            length: float(source, 21).unwrap_or(1.),
            maximum_velocity: float(source, 26).unwrap_or(1.),
            offense: if ammo {
                1.
            } else {
                narrow(float(source, 62).unwrap_or(1.) + f64::from(offense))
            },
            velocity_estimated: 0,
        });
    }
    profile.weapon_mask = (highlight != 0).then_some((highlight, color));
}

#[cfg(test)]
mod tests {
    use super::super::live_profile;
    use super::*;
    use bace_content::Property;
    use bace_wire::AppraisalLimits;

    fn rolled() -> WeenieV1 {
        let mut weapon = WeenieV1 {
            schema_version: 1,
            weenie_id: 126,
            class_name: "rolled".into(),
            weenie_type: 6,
            last_modified: None,
            properties: Default::default(),
        };
        weapon.properties.ints.extend([
            Property { id: 49, value: 32 },
            Property { id: 44, value: 20 },
        ]);
        weapon.properties.floats.extend([
            Property { id: 22, value: 0.5 },
            Property {
                id: 29,
                value: 1.125,
            },
            Property {
                id: 62,
                value: 1.125,
            },
        ]);
        weapon
    }

    #[test]
    fn ace_weapon_profile_bytes_and_defense_property_use_both_live_layers() {
        // WeaponProfile.cs and AppraiseInfo.BuildWeapon. A 20 max, 50%
        // variance weapon becomes 24–32 with a 25% spread. Defense is
        // reported separately as Float29, with the only detrimental bit.
        let item = Mods {
            time: -10,
            damage: 4,
            offense: 0.125,
            defense: 0.125,
            variance: 0.5,
            damage_mod: 0.25,
        };
        let wielder = Mods {
            time: -30,
            damage: 8,
            offense: 0.25,
            defense: -0.25,
            ..Default::default()
        };
        let profile = live_profile(&rolled(), item, wielder);
        assert!(profile.doubles.contains(&(29, 1.0)));
        let bytes = profile
            .encode(
                0x5000_0001,
                7,
                0x8000_0001,
                AppraisalLimits {
                    table_entries: 1024,
                    string_bytes: 4096,
                    message_bytes: 4096,
                },
            )
            .unwrap();
        let tail = &bytes[bytes.len() - 64..];
        assert_eq!(&tail[4..8], &0u32.to_le_bytes());
        assert_eq!(&tail[12..16], &32u32.to_le_bytes());
        assert_eq!(&tail[16..24], &0.25f64.to_le_bytes());
        assert_eq!(&tail[24..32], &1.25f64.to_le_bytes());
        assert_eq!(&tail[48..56], &1.5f64.to_le_bytes());
        assert_eq!(&tail[60..], &[63, 0, 61, 0]);
    }

    #[test]
    fn ace_weapon_exceptions_keep_the_item_roll() {
        let mut source = rolled();
        let item = Mods {
            damage: 1,
            offense: 0.125,
            defense: 0.125,
            ..Default::default()
        };
        let wielder = Mods {
            damage: 4,
            offense: 0.25,
            defense: 0.25,
            ..Default::default()
        };
        source.weenie_type = 4;
        source.properties.ints.push(Property {
            id: 46,
            value: 0x10,
        });
        let bow = live_profile(&source, item, wielder).weapon.unwrap();
        assert_eq!((bow.offense, bow.damage), (1.125, 25));
        source.weenie_type = 5;
        let ammo = live_profile(&source, item, wielder).weapon.unwrap();
        assert_eq!((ammo.offense, ammo.damage), (1., 21));
        source.weenie_type = 35;
        let caster = live_profile(&source, item, wielder);
        assert_eq!(caster.weapon, None);
        assert_eq!(caster.weapon_mask, Some((2, 2)));
        assert!(caster.doubles.contains(&(29, 1.5)));
        source.weenie_type = 6;
        source.properties.ints.pop();
        source.properties.ints.push(Property {
            id: 36,
            value: 9999,
        });
        let immune = live_profile(&source, item, wielder);
        assert!(immune.doubles.contains(&(29, 1.25)));
        let weapon = immune.weapon.unwrap();
        assert_eq!((weapon.offense, weapon.damage), (1.25, 21));
    }
}

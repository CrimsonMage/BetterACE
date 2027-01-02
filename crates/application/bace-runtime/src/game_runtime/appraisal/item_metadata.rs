//! Pinned ACE 47edade3 AppraiseInfo.BuildProfile lines 79–96. The client
//! combines CraftsmanName (String 25) with the two public restriction bits.
//! Instance IDs, account names and server decay clocks are not display names.
use super::{AppraisalProfile, set_int};
use bace_content::WeenieV1;
use bace_inventory::lifespan::{Lifespan, REMAINING_LIFESPAN};

pub(super) fn apply(profile: &mut AppraisalProfile, source: &WeenieV1, unix_millis: u64) {
    // Existing flags, including explicit false, take precedence in ACE.
    for (instance, flag) in [(38, 85), (31, 94)] {
        if source
            .properties
            .instance_ids
            .iter()
            .any(|p| p.id == instance && p.value != 0)
            && !profile.booleans.iter().any(|(id, _)| *id == flag)
        {
            profile.booleans.push((flag, true));
        }
    }
    // Never substitute ScribeAccount (String 23) for the public maker, or
    // expose account names via the item inspection path.
    profile.strings.retain(|(id, _)| *id != 23);
    let remaining = REMAINING_LIFESPAN as u16;
    if let Some(lifespan) = Lifespan::from_item(source) {
        set_int(
            &mut profile.integers,
            remaining,
            lifespan.remaining(unix_millis),
        );
    } else {
        // Int 268 is ephemeral. A stale save cannot create a timer.
        profile.integers.retain(|(id, _)| *id != remaining);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::Property;

    fn timed_item() -> WeenieV1 {
        let mut item = WeenieV1 {
            schema_version: 1,
            weenie_id: 27,
            weenie_type: 1,
            class_name: "crafted".into(),
            last_modified: None,
            properties: Default::default(),
        };
        item.properties.ints.extend([
            Property {
                id: 98,
                value: 1000,
            },
            Property {
                id: 267,
                value: 3600,
            },
            Property {
                id: 268,
                value: 555,
            },
        ]);
        item.properties.strings.extend([
            Property {
                id: 25,
                value: "Ada".into(),
            },
            Property {
                id: 23,
                value: "private-account".into(),
            },
        ]);
        item.properties.instance_ids.extend([
            Property {
                id: 31,
                value: 0x50000017,
            },
            Property {
                id: 38,
                value: 0x50000017,
            },
            Property {
                id: 17,
                value: 0x50000042,
            },
        ]);
        item.properties.floats.extend([
            Property {
                id: 44,
                value: 27.0,
            },
            Property {
                id: 49,
                value: 3000.0,
            },
        ]);
        item
    }

    fn panel(item: &WeenieV1, unix_millis: u64) -> AppraisalProfile {
        let mut panel = super::super::source_profile(item);
        apply(&mut panel, item, unix_millis);
        panel
    }

    #[test]
    fn crafted_timed_item_matches_identify_response_with_both_restriction_bits() {
        // Literal ACE GameEventIdentifyObjectResponse + AppraiseInfoExtensions
        // table layout. 4600 - 1000.250 = 3599.750, truncated to 3599.
        let item = timed_item();
        let profile = panel(&item, 1_000_250);
        let bytes = profile
            .encode(
                1,
                2,
                3,
                bace_wire::AppraisalLimits {
                    table_entries: 16,
                    string_bytes: 64,
                    message_bytes: 256,
                },
            )
            .unwrap();
        assert_eq!(
            bytes,
            [
                0xb0, 0xf7, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 0xc9, 0, 0, 0, 3, 0, 0, 0, 0x0b, 0, 0, 0,
                1, 0, 0, 0, 3, 0, 16, 0, 98, 0, 0, 0, 0xe8, 3, 0, 0, 0x0b, 1, 0, 0, 0x10, 0x0e, 0,
                0, 0x0c, 1, 0, 0, 0x0f, 0x0e, 0, 0, 2, 0, 8, 0, 85, 0, 0, 0, 1, 0, 0, 0, 94, 0, 0,
                0, 1, 0, 0, 0, 1, 0, 8, 0, 25, 0, 0, 0, 3, 0, b'A', b'd', b'a', 0, 0, 0
            ]
        );
        assert_eq!(
            panel(&item, 4_599_001).integers,
            [(98, 1000), (267, 3600), (268, 0)]
        );
        assert_eq!(
            panel(&item, 4_601_999).integers,
            [(98, 1000), (267, 3600), (268, -1)]
        );
        assert_eq!(item.properties.ints[2].value, 555);
    }

    #[test]
    fn no_timer_or_name_is_inferred_from_creator_or_private_account() {
        let mut item = timed_item();
        item.properties.ints.retain(|p| p.id != 267);
        item.properties.instance_ids.retain(|p| p.id != 38);
        item.properties.instance_ids[0].value = 0;
        item.properties.strings.retain(|p| p.id != 25);
        let profile = panel(&item, 1_000_000);
        assert_eq!(profile.integers, [(98, 1000)]);
        assert!(profile.booleans.is_empty());
        assert!(profile.strings.is_empty());
    }

    #[test]
    fn craftsman_credit_is_independent_of_each_binding_and_explicit_false_wins() {
        for (instance, flag) in [(38, 85), (31, 94)] {
            let mut item = timed_item();
            item.properties.instance_ids.retain(|p| p.id == instance);
            let profile = panel(&item, 1_000_000);
            assert_eq!(profile.strings, [(25, "Ada".into())]);
            assert_eq!(profile.booleans, [(flag, true)]);
            item.properties.bools.push(Property {
                id: u32::from(flag),
                value: false,
            });
            assert_eq!(panel(&item, 1_000_000).booleans, [(flag, false)]);
        }
        let mut item = timed_item();
        item.properties.instance_ids.clear();
        let profile = panel(&item, 1_000_000);
        assert_eq!(profile.strings, [(25, "Ada".into())]);
        assert!(profile.booleans.is_empty());
    }
}

#[cfg(test)]
mod replay;

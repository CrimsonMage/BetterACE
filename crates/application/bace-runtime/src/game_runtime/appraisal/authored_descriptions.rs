//! Retail da50a013 index pack 09, ItemExamineUI.cpp:2473–2491,2554–2564,
//! 4691–4808. The client supplies the effect labels separately from lore.
use super::{AppraisalLimits, source_profile};
use bace_content::{Property, WeenieV1};
use bace_storage_codec::{PackKey, PackLookup};

fn item(id: u32, kind: u32) -> WeenieV1 {
    WeenieV1 {
        schema_version: 1,
        weenie_id: id,
        class_name: "armor-bypass-test".into(),
        weenie_type: kind,
        last_modified: None,
        properties: Default::default(),
    }
}

#[test]
fn rending_preserves_both_descriptions_and_the_imbue() {
    for kind in [6, 3] {
        for id in [179, 303, 304, 305, 306] {
            let mut source = item(1, kind);
            source.properties.ints.push(Property { id, value: 7 });
            source.properties.strings.extend([
                Property {
                    id: 15,
                    value: "Short".into(),
                },
                Property {
                    id: 16,
                    value: "Lore".into(),
                },
            ]);
            let panel = source_profile(&source);
            assert!(panel.integers.contains(&(id as u16, 7)));
            assert!(panel.strings.contains(&(15, "Short".into())));
            assert!(panel.strings.contains(&(16, "Lore".into())));
            let bytes = panel
                .encode(
                    1,
                    2,
                    3,
                    AppraisalLimits {
                        table_entries: 1024,
                        string_bytes: 4096,
                        message_bytes: 4096,
                    },
                )
                .unwrap();
            assert!(bytes.windows(4).any(|s| s == b"Lore"));
            assert!(!bytes.windows(5).any(|s| s == b"Armor"));
        }
    }
}

#[test]
fn cleaving_keeps_the_marker_and_leaves_short_lore_unchanged() {
    let mut source = item(1, 6);
    source.properties.floats.push(Property {
        id: 155,
        value: 1.0,
    });
    assert!(source_profile(&source).strings.is_empty());
    source.properties.strings.push(Property {
        id: 15,
        value: "An old axe.".into(),
    });
    let panel = source_profile(&source);
    assert!(panel.doubles.contains(&(155, 1.0)));
    assert_eq!(panel.strings, [(15, "An old axe.".into())]);
    source.properties.strings[0].value = "A".repeat(4096);
    assert_eq!(
        source_profile(&source).strings[0].1,
        source.properties.strings[0].value
    );
}

#[test]
fn ordinary_front_arc_cleave_and_resistance_cleaving_do_not_bypass_armor() {
    let mut source = item(1, 6);
    source.properties.ints.extend([
        Property { id: 292, value: 3 },
        Property { id: 263, value: 16 },
    ]);
    source.properties.floats.push(Property {
        id: 157,
        value: 1.0,
    });
    source.properties.strings.push(Property {
        id: 16,
        value: "Lore".into(),
    });
    assert_eq!(source_profile(&source).strings, [(16, "Lore".into())]);
}

#[test]
fn sunstone_bags_keep_the_original_use_text() {
    // ACE-World v0.9.295 weenie_properties_string rows 10300, 10366, 61345, 60895.
    for id in [21079, 29582, 30103, 36627] {
        let mut source = item(id, 44);
        source.properties.strings.push(Property {
            id: 14,
            value: "Apply this material to a treasure-generated weapon to imbue the target with Armor Rending. Armor Rending gives the item the ability to ignore some of its opponent's armor. The amount of armor it ignores depends on the attack skill of the wielder.".into(),
        });
        let panel = source_profile(&source);
        assert_eq!(
            panel.strings,
            [(14, source.properties.strings[0].value.clone())]
        );
        source.properties.strings[0].value = "Custom usage.".into();
        assert_eq!(
            source_profile(&source).strings,
            [(14, "Custom usage.".into())]
        );
    }
}

#[test]
#[ignore = "requires approved full native pack"]
fn sunstones_and_weeping_weapons_match_the_authored_pack() {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let pack = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    for id in [21079, 29582, 30103, 36627, 24198, 24199] {
        let PackLookup::Record(row) = pack.lookup(PackKey { namespace: 1, id }).unwrap() else {
            panic!("missing WCID {id}");
        };
        let source = bace_content_tools::decode(row.bytes()).unwrap();
        let panel = source_profile(&source);
        for property in 14..=16 {
            let authored = source.properties.strings.iter().find(|p| p.id == property);
            let sent = panel.strings.iter().find(|p| p.0 == property as u16);
            assert_eq!(
                sent.map(|p| &p.1),
                authored.map(|p| &p.value),
                "WCID {id}, property {property}"
            );
        }
    }
}

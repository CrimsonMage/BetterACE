//! ACE 47edade3 AppraiseInfo.BuildProperties and BuildSpells.
//! Retail da50a013 ItemExamineUI.cpp:3529–3603 reads Int89/90 for ordinary
//! boosters, Int90 and Float100 for healers flagged 0x10000.
use super::*;
use crate::game_runtime::healing_kits::preparation::profile;
use bace_entity::EntityVital;
use bace_storage_codec::{PackKey, PackLookup};

#[test]
#[ignore = "requires approved full native pack"]
fn accepted_consumables_and_kits_agree_with_item_examine_fields() {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let mut cursor = Some(PackKey {
        namespace: 0,
        id: u64::MAX,
    });
    let mut kits = [0; 3];
    let mut food = [0; 3];
    let mut spells = 0;
    let mut negative = 0;
    let mut unlimited = 0;
    let mut inert = Vec::new();
    'scan: loop {
        let batch = generation.scan(cursor, 256).unwrap();
        if batch.is_empty() {
            break;
        }
        for (key, lookup) in batch {
            cursor = Some(key);
            if key.namespace > 1 {
                break 'scan;
            }
            let PackLookup::Record(record) = lookup else {
                continue;
            };
            let w = bace_content_tools::decode(record.bytes()).unwrap();
            if !matches!(w.weenie_type, 18 | 28) {
                continue;
            }
            let panel = source_profile(&w);
            for row in &w.properties.strings {
                if matches!(row.id, 14..=16) {
                    assert!(panel.strings.contains(&(row.id as u16, row.value.clone())));
                }
            }
            let Some(boost) = int(&w, 89) else {
                if let Some(spell) = data_id(&w, 28) {
                    assert_eq!(panel.spells.first(), Some(&spell));
                    assert!(profile(&w, &w).unwrap().vital.is_none());
                    spells += 1;
                } else {
                    assert!(profile(&w, &w).is_err());
                    inert.push(w.weenie_id);
                }
                continue;
            };
            let prepared = profile(&w, &w).unwrap();
            assert!(panel.integers.contains(&(89, boost)));
            assert!(panel.integers.contains(&(90, prepared.boost_value)));
            let (vital, index) = match boost {
                2 => (EntityVital::Health, 0),
                4 => (EntityVital::Stamina, 1),
                6 => (EntityVital::Mana, 2),
                _ => panic!("invalid BoosterEnum for {}", w.weenie_id),
            };
            assert_eq!(prepared.vital, Some(vital));
            if w.weenie_type == 28 {
                assert_eq!(prepared.motion(), 0x1000_010e);
                assert!(
                    panel
                        .doubles
                        .iter()
                        .any(|&(id, value)| id == 100 && value as f32 == prepared.healkit_mod)
                );
                assert!(panel.integers.contains(&(92, int(&w, 92).unwrap())));
                kits[index] += 1;
                unlimited += usize::from(prepared.unlimited_use);
            } else {
                assert_eq!(
                    prepared.motion(),
                    if data_id(&w, 23) == Some(65) {
                        0x4000_001b
                    } else {
                        0x4000_001a
                    }
                );
                food[index] += 1;
                negative += usize::from(prepared.boost_value < 0);
            }
        }
    }
    assert_eq!(kits, [15, 5, 5]);
    assert_eq!(unlimited, 3);
    assert_eq!(food, [105, 313, 83]);
    assert_eq!((negative, spells), (6, 18));
    assert_eq!(inert, [29115, 29121, 29215, 72980]);
}

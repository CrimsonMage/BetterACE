//! Pinned ACE 47edade3 Scroll.cs and Player_Spells.LearnSpellWithNetworking.
//! Resolve the owned instance's SpellDID from the same verified table as login.
//! Learning does not require a castable projectile, formula, target, or mana.
use super::PreparedHealingResult;
use bace_content::WeenieV1;
use bace_simulation::{PreparedConsumable, PreparedHealingKit, PreparedScroll};
use std::sync::Arc;

fn definition(item: &WeenieV1, table: &bace_dat::SpellTable) -> Result<PreparedScroll, String> {
    let id = item
        .properties
        .data_ids
        .iter()
        .find(|p| p.id == 28)
        .map(|p| p.value)
        .filter(|id| (1..=65535).contains(id))
        .ok_or("invalid scroll SpellDID")?;
    let row = table.spells.get(&id).ok_or("unknown scroll SpellDID")?;
    if item.weenie_type != 34 || row.name.is_empty() || row.name.len() > 1024 {
        return Err("invalid scroll source".into());
    }
    Ok(PreparedScroll {
        spell: id as u16,
        name: row.name.clone(),
        power: row.power,
        school: bace_magic::MagicSchool::from_native_id(row.school)
            .ok_or("unknown scroll school")?,
        stance: None,
    })
}

pub(super) fn prepare(
    assets: &mut crate::region_activation::VerifiedRegionAssets,
    player: &WeenieV1,
    current: bace_motion::SourceMotionState,
    item: &WeenieV1,
    table: &bace_dat::SpellTable,
) -> PreparedHealingResult {
    let mut scroll = definition(item, table)?;
    let motion = assets.prepare_scroll_motion(player, current, &mut scroll)?;
    Ok((
        PreparedHealingKit {
            vital: None,
            consumable: Some(PreparedConsumable {
                sound: 0,
                spell: None,
                scroll: Some(Arc::new(scroll)),
            }),
            boost_value: 0,
            healkit_mod: 1.0,
            unlimited_use: false,
            max_structure: None,
            template_value: None,
            activation: Some(crate::player_assets::prepare_item_activation_requirements(
                item,
            )?),
        },
        motion,
    ))
}

pub(super) fn rejection(
    scroll: &PreparedScroll,
    error: bace_simulation::HealingKitError,
) -> Option<String> {
    use bace_magic::MagicSchool;
    use bace_simulation::HealingKitError as E;
    let skill = match scroll.school {
        MagicSchool::War => "War Magic",
        MagicSchool::Life => "Life Magic",
        MagicSchool::Item => "Item Enchantment",
        MagicSchool::Creature => "Creature Enchantment",
        MagicSchool::Void => "Void Magic",
    };
    match error {
        E::AlreadyKnown => Some("You already know that spell!".into()),
        E::SchoolUntrained => Some(format!("You are not trained in {skill}!")),
        E::SchoolTooLow => Some(format!(
            "You are not skilled enough in {skill} to learn this spell."
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_storage_codec::{PackKey, PackLookup};
    use std::path::PathBuf;

    #[test]
    #[ignore = "requires approved DATs and accepted full native pack"]
    fn accepted_scrolls_resolve_their_own_ace_school_and_power() {
        let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let generation = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        let dat = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
        let mut assets = crate::region_activation::VerifiedRegionAssets::open(
            &crate::region_activation::RegionAssetManifest {
                portal: dat.join("client_portal.dat"),
                cell: dat.join("client_cell_1.dat"),
                portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4"
                    .into(),
                cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e"
                    .into(),
                store: None,
            },
        )
        .unwrap();
        let table = assets.prepare_world_spell_table().unwrap();
        let mut cursor = Some(PackKey {
            namespace: 0,
            id: u64::MAX,
        });
        let mut count = 0;
        let mut ids = std::collections::BTreeSet::new();
        let mut missing = Vec::new();
        'scan: loop {
            let batch = generation.scan(cursor, 256).unwrap();
            if batch.is_empty() {
                break;
            }
            for (key, lookup) in batch {
                cursor = Some(key);
                if key.namespace != 1 {
                    break 'scan;
                }
                let PackLookup::Record(record) = lookup else {
                    continue;
                };
                let item = bace_content_tools::decode(record.bytes()).unwrap();
                if item.weenie_type != 34 {
                    continue;
                }
                let Ok(scroll) = definition(&item, &table) else {
                    missing.push(item.weenie_id);
                    continue;
                };
                let id = item
                    .properties
                    .data_ids
                    .iter()
                    .find(|p| p.id == 28)
                    .unwrap()
                    .value;
                let row = &table.spells[&id];
                assert_eq!(scroll.skill(), [0, 34, 33, 32, 31, 43][row.school as usize]);
                let mut profile = bace_wire::AppraisalProfile::default();
                crate::game_runtime::appraisal::overlay_scroll(&mut profile, &item, Some(&table));
                assert!(
                    profile
                        .strings
                        .contains(&(14, "Use this item to attempt to learn its spell.".into()))
                );
                assert!(profile.strings.contains(&(
                    16,
                    format!("Inscribed spell: {}\n{}", row.name, row.description)
                )));
                assert_eq!(scroll.power, row.power);
                assert_eq!(u32::from(scroll.spell), id);
                crate::player_assets::prepare_item_activation_requirements(&item).unwrap();
                ids.insert(id);
                count += 1;
            }
        }
        assert_eq!((count, ids.len()), (2513, 2413), "invalid {missing:?}");
        assert!(missing.is_empty(), "{missing:?}");
    }
}

//! ACE-World 0.9.295 Wicked Skeleton and Weeping Axe. ACE 47edade3
//! WorldObject_Magic.GetMaxSpellLevel reads the book, independent of auras.
use super::*;
use crate::region_activation::{RegionAssetManifest, VerifiedRegionAssets};
use bace_storage_codec::{PackKey, PackLookup};
use std::path::PathBuf;

#[test]
#[ignore = "requires approved BACE_DAT_DIRECTORY and accepted full BACE_WORLD_MANIFEST"]
fn innate_and_restored_armor_cleaving_use_their_own_spellbooks_without_recasting() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let template = |id| {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing approved WCID {id}")
        };
        bace_content_tools::decode(record.bytes()).unwrap()
    };
    let directory = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let mut assets = VerifiedRegionAssets::open(&RegionAssetManifest {
        portal: directory.join("client_portal.dat"),
        cell: directory.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    })
    .unwrap();
    let mut prepare = |id, expected| {
        let source = template(id);
        let shape = assets.prepare_template(&source).unwrap();
        let creature = assets
            .prepare_creature(
                &source,
                &shape,
                crate::generator_preparation::CreatureAdmissionPolicy {
                    corpse_template: 21,
                    think_interval: 30,
                    corpse_decay_ticks: 900,
                },
            )
            .unwrap_or_else(|e| panic!("WCID {id}: {e}"));
        let profile = creature.physical.as_ref().unwrap();
        assert_eq!(profile.innate_armor_cleaving, Some(expected));
        // The skeleton supports 42 of the generic CMT's 102 movements.
        assert_eq!(profile.maneuvers.len(), 42);
        assert!(profile.maneuvers.iter().all(|m| m.style != 0x8000_0046));
        assert_eq!(
            profile
                .maneuvers
                .iter()
                .filter(|m| m.style == 0x8000_003c)
                .count(),
            9
        );
        (source, creature)
    };
    // Seven is the highest formula level on both high-yield skeletons.
    // Bonescourge has the marker with an empty spellbook.
    prepare(31279, 0);
    prepare(31014, 7);
    let (source, creature) = prepare(31013, 7);
    let gear = [(
        EntityId(0x8000_0002),
        PreparedCreatureEquipment {
            source: template(24198),
            source_destination: Some(2),
            wielded_location: 0x100000,
            death_drop: true,
            parent_index: None,
            inventory_slot: 0,
            equip_order: Some(0),
        },
    )];
    let restore = |table: &bace_dat::SpellTable| {
        prepare_restored_creature_loadout(
            EntityId(0x8000_0001),
            &source,
            &gear,
            &creature,
            &BTreeMap::new(),
            table,
        )
    };
    let table = assets.prepare_world_spell_table().unwrap();
    let loadout = restore(&table).unwrap();
    assert_eq!(loadout.profile.innate_armor_cleaving, Some(7));
    assert!(loadout.enchantments.is_empty());
    let book = &loadout.death_items[0].properties.spell_book;
    assert_eq!(book.len(), 1);
    assert_eq!(book[0].id, 2686);
    let level = bace_magic::spell_formula_level(&table.spells[&2686].formula);
    assert_eq!(
        loadout.profile.main.as_ref().unwrap().armor_cleaving,
        Some(level as u8)
    );
    // The restored weapon still needs its metadata even when casts are disabled.
    let mut missing = (*table).clone();
    missing.spells.remove(&2686).unwrap();
    assert!(restore(&missing).is_err());
}

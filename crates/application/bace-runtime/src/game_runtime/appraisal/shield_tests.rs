//! Indexed retail da50a013 ItemExamineUI.cpp:2804-2849. In the local retail
//! session the Round Shield read 20/20, then 220/115 with Impenetrability VI.
//! ACE 47edade3 ArmorMask.ArmorLevel is bit 0 for both highlight and color.
use super::*;
use bace_content::{Property, WeenieV1};
use bace_magic::{EnchantmentEntry, EnchantmentRegistry, EnchantmentSpec, MagicSchool};
use bace_storage_codec::{PackKey, PackLookup};

fn shield() -> WeenieV1 {
    let mut w = WeenieV1 {
        schema_version: 1,
        weenie_id: 93,
        class_name: "shieldround".into(),
        weenie_type: 2,
        last_modified: None,
        properties: Default::default(),
    };
    w.properties.ints.extend([
        Property { id: 51, value: 4 },
        Property { id: 28, value: 20 },
    ]);
    w
}

#[test]
fn client_reads_unclipped_armor_level_even_for_legacy_shield_value_only() {
    let mut w = shield();
    let panel = source_profile(&w);
    assert!(panel.integers.contains(&(28, 20)));
    assert_eq!(panel.armor_mask, None);
    w.properties.ints[1] = Property { id: 56, value: 180 };
    let panel = source_profile(&w);
    assert!(panel.integers.contains(&(28, 180)));
    assert!(!panel.integers.iter().any(|p| p.0 == 56));
    w.properties.ints.push(Property { id: 28, value: 250 });
    let mut panel = source_profile(&w);
    assert!(panel.integers.contains(&(28, 250)));
    let mut q = bace_gameplay_api::weapon_combat::PhysicalQuality {
        raw: 0.,
        increasing: 1.,
        decreasing: 1.,
        additive_increasing: 0.,
        additive_decreasing: -30.,
    };
    overlay_shield(&mut panel, &w, Some(q));
    assert!(panel.integers.contains(&(28, 220)));
    assert_eq!(panel.armor_mask, Some((1, 0)));
    q.additive_increasing = 200.;
    q.additive_decreasing = 0.;
    overlay_shield(&mut panel, &w, Some(q));
    assert!(panel.integers.contains(&(28, 450)));
    assert_eq!(panel.armor_mask, Some((1, 1)));
    assert_eq!(panel.integers.iter().filter(|p| p.0 == 28).count(), 1);
    w.properties.ints[0].value = 1;
    w.properties.ints.retain(|p| p.id != 28);
    let mut panel = source_profile(&w);
    overlay_shield(&mut panel, &w, Some(q));
    assert!(!panel.integers.iter().any(|p| p.0 == 28));
}

#[test]
#[ignore = "requires approved world pack and portal DAT"]
fn retail_shield_item_buff_reaches_combat_and_appraisal_and_expires() {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let pack = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let load = |id| {
        let PackLookup::Record(row) = pack.lookup(PackKey { namespace: 1, id }).unwrap() else {
            panic!("item")
        };
        bace_content_tools::decode(row.bytes()).unwrap()
    };
    let directory = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let mut dat = bace_dat::DatArchive::open_verified(
        directory.join("client_portal.dat"),
        "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4",
    )
    .unwrap();
    let filter =
        bace_dat::QualityFilter::decode(&dat.read(bace_dat::QualityFilter::RECORD_ID).unwrap())
            .unwrap();
    assert!(filter.allows_int(28));
    assert!(!filter.allows_int(56));
    let PackLookup::Record(record) = pack
        .lookup(PackKey {
            namespace: 38,
            id: 1486,
        })
        .unwrap()
    else {
        panic!("Impenetrability VI")
    };
    let bace_content::WorldRecordV1::Spell(row) =
        bace_content_tools::decode_world_record(record.bytes()).unwrap()
    else {
        panic!("spell")
    };
    assert_eq!((row.stat_mod_key, row.stat_mod_val), (Some(28), Some(200.)));
    let spell = EnchantmentEntry {
        spell: 1486,
        caster: 1,
        school: MagicSchool::Item,
        spec: EnchantmentSpec {
            category: 160,
            power: 250,
            duration: 2700.,
            layer: 1,
            stat_type: row.stat_mod_type.unwrap(),
            stat_key: 28,
            value: 200.,
            beneficial: true,
            set_id: None,
        },
        start_time: 0.,
        is_set_spell: false,
        is_level8_aura: false,
        metadata: Default::default(),
    };
    let empty = EnchantmentRegistry::new(8).unwrap();
    let active = EnchantmentRegistry::restore(8, 1, vec![spell]).unwrap();
    let round = load(93);
    let diamond = load(33257);
    let weapon = load(46373);
    assert_eq!(int(&round, 56), None);
    assert_eq!(int(&diamond, 56), Some(180));
    assert!(!bace_combat::preparation::is_shield(&weapon));
    for (source, base) in [(&round, 20), (&diamond, 250)] {
        for (registry, bonus) in [(&empty, 0), (&active, 200), (&active, 200), (&empty, 0)] {
            let projected = crate::player_assets::prepare_player_physical_qualities(
                EntityId(1),
                &weapon,
                &empty,
                &[(EntityId(2), source, registry)],
                &filter,
            )
            .unwrap();
            let q = projected
                .iter()
                .find(|q| {
                    q.entity == 2
                        && q.stat == 56
                        && q.family == bace_combat::preparation::PhysicalQualityFamily::Int
                })
                .unwrap();
            assert_eq!(
                bace_combat::physical::enchanted(q.details),
                f64::from(base + bonus)
            );
            let mut panel = source_profile(source);
            overlay_shield(
                &mut panel,
                source,
                Some(
                    bace_magic::enchant_physical_quality(registry, 4, 56, 0., true)
                        .unwrap()
                        .0,
                ),
            );
            assert!(panel.integers.contains(&(28, base + bonus)));
            assert_eq!(panel.armor_mask, (bonus > 0).then_some((1, 1)));
        }
    }
}

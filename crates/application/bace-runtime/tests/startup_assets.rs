use bace_runtime::region_activation::{RegionAssetManifest, VerifiedRegionAssets};
use std::{path::PathBuf, sync::Arc};

#[test]
#[ignore = "requires approved BACE_DAT_DIRECTORY and complete BACE_WORLD_MANIFEST with derived indexes"]
fn complete_accepted_world_and_dat_prepare_real_startup_dependencies() {
    let directory = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").expect("DAT directory"));
    let path =
        PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").expect("accepted world manifest"));
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = Arc::new(
        manifest
            .open(path.parent().unwrap(), Default::default())
            .unwrap(),
    );
    let approved = RegionAssetManifest {
        portal: directory.join("client_portal.dat"),
        cell: directory.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    };
    let mut assets = VerifiedRegionAssets::open(&approved).unwrap();
    let prepared = assets
        .prepare_runtime_startup_assets(&generation, Default::default())
        .unwrap();
    assert!(prepared.runtime.spell_rows.len() > 5000);
    assert!(!prepared.runtime.projectile_shapes.is_empty());
    assert!(!prepared.runtime.component_templates.is_empty());
    assert!(prepared.treasure.templates.len() > 1400);
    for id in [273, 49485] {
        assert_eq!(prepared.treasure.templates[&id].weenie_id, id);
    }
    // Patches 0.9.295 weenie_properties_d_i_d row 134347. This cooking
    // scroll is reachable by spell progression but absent from ScrollWcids.
    assert_eq!(prepared.treasure.scrolls_by_spell.get(&1719), Some(&5960));
    assert_eq!(prepared.creatures.corpse_decay_ticks, 5400);
    first_death_and_repeat_vitae(&prepared.vitae_template);
    let source = prepared.treasure.templates.len();
    let rows = prepared.runtime.spell_rows.len();
    let shapes = prepared.runtime.projectile_shapes.len();
    println!(
        "startup closure: {source} treasure templates, {rows} spell rows, {shapes} projectile shapes"
    );
}

fn first_death_and_repeat_vitae(template: &bace_magic::EnchantmentEntry) {
    // Pinned ACE EnchantmentManager.UpdateVitae, Patches v0.9.295 spell
    // 666 and the approved SpellTable. A new character has no prior Vitae.
    let actor = 0x5000_0001;
    let mut registry = bace_magic::EnchantmentRegistry::new(1).unwrap();
    assert!(matches!(
        registry.propose_vitae(actor, None, Some(0.95), None),
        Err(bace_magic::RegistryError::MissingEntry)
    ));
    let first = registry
        .propose_vitae(actor, Some(template), Some(0.95), None)
        .unwrap();
    let entry = first.entry().unwrap();
    assert_eq!((entry.spell, entry.caster), (666, actor));
    assert_eq!(entry.school, bace_magic::MagicSchool::Creature);
    assert_eq!(entry.metadata.enchantment_category, 4);
    assert_eq!((entry.spec.category, entry.spec.power), (204, 30));
    assert_eq!((entry.spec.duration, entry.spec.layer), (-1., 1));
    assert_eq!((entry.spec.stat_type, entry.spec.stat_key), (10_510_354, 0));
    assert_eq!(entry.spec.value, 0.95);
    registry.adopt_vitae(first).unwrap();
    let repeat = registry
        .propose_vitae(actor, None, Some(0.90), None)
        .unwrap();
    registry.adopt_vitae(repeat).unwrap();
    assert_eq!(registry.entries().len(), 1);
    assert_eq!(registry.entries()[0].spec.value, 0.90);
}

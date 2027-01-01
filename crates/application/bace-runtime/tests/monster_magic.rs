use bace_runtime::region_activation::{RegionAssetManifest, VerifiedRegionAssets};
use bace_storage_codec::{PackKey, PackLookup};
use bace_types::EntityId;
use std::{path::PathBuf, sync::Arc};
#[test]
#[ignore = "requires the pinned full BACE_WORLD_MANIFEST and approved BACE_DAT_DIRECTORY"]
fn generated_monster_spellbooks_and_cast_motions() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let mut pack = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    // Zero is a valid initial generation, including for the server cast worker.
    pack.generation = 0;
    let generation = Arc::new(
        pack.open(path.parent().unwrap(), Default::default())
            .unwrap(),
    );
    let dat = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let manifest = RegionAssetManifest {
        portal: dat.join("client_portal.dat"),
        cell: dat.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    };
    let record = |namespace, id| {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace, id }).unwrap()
        else {
            panic!("missing {namespace}/{id}")
        };
        record
    };

    let mut assets = VerifiedRegionAssets::open(&manifest).unwrap();
    for wcid in [12, 23, 44480, 88139] {
        let source = bace_content_tools::decode(record(1, wcid).bytes()).unwrap();
        let physical = assets.prepare_template(&source).unwrap();
        let creature = assets
            .prepare_creature(
                &source,
                &physical,
                bace_runtime::generator_preparation::CreatureAdmissionPolicy {
                    corpse_template: 300,
                    think_interval: 15,
                    corpse_decay_ticks: 1800,
                },
            )
            .unwrap();
        let mut loadout = bace_runtime::generator_equipment::prepare_creature_loadout(
            EntityId(0x8000_0001),
            &source,
            &[],
            &creature,
            &Default::default(),
        )
        .unwrap();
        assets
            .prepare_npc_loadout_motions(&source, &mut loadout, &[], &generation)
            .unwrap();
        let combat = loadout.combat_assets.unwrap();
        // SecondaryAttributeTable 0x0e000003 in the pinned portal.
        // Health uses Endurance / 2, Stamina Endurance and Mana Self.
        assert_eq!(
            combat.vital_formulas,
            creature.combat_assets.as_ref().unwrap().vital_formulas
        );
        assert_eq!(
            combat
                .vital_formulas
                .map(|f| (f.enabled, f.attribute1, f.attribute2, f.divisor)),
            [(true, 2, 0, 2), (true, 2, 0, 1), (true, 6, 0, 1)]
        );
        assert!(!combat.monster_cast_motions.is_empty());
        for motion in &combat.monster_cast_motions {
            assert_eq!((motion.motion, motion.speed), (0x400000d3, 2.));
            assert!(motion.stop_chain().is_some());
        }
        let mut book = combat.monster_spellbook().unwrap().unwrap();
        let expected = match wcid {
            12 => 28,
            23 => 1239,
            _ => 5370,
        };
        if wcid == 12 {
            assert_eq!(book.entries().len(), 1);
            assert_eq!(book.select(1., &[0.039]).unwrap(), Some(28));
            assert_eq!(book.select(3.999, &[0.]).unwrap(), None);
            assert_eq!(book.select(4., &[0.041]).unwrap(), None);
        } else {
            let mut draws = vec![1.; book.entries().len()];
            draws[book
                .entries()
                .iter()
                .position(|e| e.spell == expected)
                .unwrap()] = 0.02;
            assert_eq!(book.select(1., &draws).unwrap(), Some(expected));
        }
        assert!(
            combat
                .server_magic
                .definitions
                .iter()
                .any(|d| d.spell.spell.id == expected)
        );
    }

    use bace_runtime::server_magic_assets::{ServerMagicAssets, ServerMagicWork};
    // Scan the whole accepted creature set. This explicitly records unsupported
    // spell rows without changing the published pack or staging DAT assets.
    let mut server = ServerMagicAssets::open(&manifest).unwrap();
    let mut cursor = Some(PackKey {
        namespace: 0,
        id: u64::MAX,
    });
    let mut spells = std::collections::BTreeSet::new();
    let mut rejected = Vec::new();
    let mut nether_sources = Vec::new();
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
            let source = bace_content_tools::decode(record.bytes()).unwrap();
            if source.weenie_type != 10 || source.properties.spell_book.is_empty() {
                continue;
            }
            let source = Arc::new(source);
            for entry in &source.properties.spell_book {
                let id = u32::try_from(entry.id).unwrap();
                if id == 5370 {
                    nether_sources.push((source.weenie_id, entry.value));
                }
                if entry.value < 2. || !spells.insert(id) {
                    continue;
                }
                let work = ServerMagicWork {
                    token: 1,
                    actor: EntityId(2),
                    source_revision: 0,
                    source: source.clone(),
                    generation: generation.clone(),
                    spell: id,
                    instant: true,
                    motion: None,
                };
                match server.prepare(&work) {
                    Err(reason) => rejected.push((id, reason)),
                    Ok(prepared) => {
                        let definition = &prepared.spell.definition;
                        let spell = &definition.spell.spell;
                        assert_eq!(spell.id, id);
                        use bace_magic::ProjectileShape::*;
                        let expected = match id {
                            1836 => (Strike, 12, [3, 3, 2], 16),
                            3931 => (Ring, 9, [9, 1, 1], 0),
                            4096 => (Group, 5, [1, 8, 1], 16),
                            5370 => (Streak, 1, [1, 1, 1], 16),
                            _ => continue,
                        };
                        let bace_magic::SpellEffect::Projectile(p) = &spell.effect else {
                            panic!()
                        };
                        assert_eq!(
                            (p.shape, p.count, p.dimensions, definition.target_mask),
                            expected
                        );
                        assert!(p.valid_grid_count());
                    }
                }
            }
        }
    }
    assert_eq!(spells.len(), 1140);
    assert!(rejected.is_empty(), "{rejected:?}");
    // Same display name and projectile, different ACE SpellId, category and
    // impact routing. TestStreakDoTMajor must never borrow NetherStreak8.
    for (id, min, max) in [(5348, 126, 162), (5370, 120, 154)] {
        let prepared = server
            .prepare(&ServerMagicWork {
                token: 1,
                actor: EntityId(2),
                source_revision: 0,
                source: Arc::new(bace_content_tools::decode(record(1, 44480).bytes()).unwrap()),
                generation: generation.clone(),
                spell: id,
                instant: true,
                motion: None,
            })
            .unwrap();
        let definition = &prepared.spell.definition;
        let bace_magic::SpellEffect::Projectile(p) = &definition.spell.spell.effect else {
            panic!()
        };
        assert_eq!(
            (p.template, p.minimum_damage, p.maximum_damage),
            (43231, min, max)
        );
        assert_eq!(p.shape, bace_magic::ProjectileShape::Streak);
        if id == 5348 {
            assert!(p.enchantment.is_none());
        } else {
            let e = p.enchantment.as_ref().unwrap();
            assert_eq!((e.category, e.power, e.duration), (246, 400, 0.));
            assert_eq!((e.stat_type, e.stat_key, e.value), (0, 0, 0.));
        }
    }
    let spells = assets.prepare_world_spell_table().unwrap();
    assert_eq!(nether_sources, [(44480, 2.03), (88139, 2.05)]);
    let base = &spells.spells[&5370];
    // ACE 47edade3 Entity/SpellProperties.cs:111-161 defaults missing
    // DotDuration to zero. The DAT supplies no enchantment duration either.
    assert_eq!((base.school, base.non_component_target_type), (5, 16));
    assert!(base.enchantment.is_none());
    assert_eq!(
        (base.meta_type, base.category, base.flags),
        (15, 246, 82051)
    );
    let bace_content::WorldRecordV1::Spell(row) =
        bace_content_tools::decode_world_record(record(38, 5370).bytes()).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (row.e_type, row.base_intensity, row.variance),
        (Some(1024), Some(120), Some(34))
    );
    assert_eq!(
        (
            row.dot_duration,
            row.stat_mod_type,
            row.stat_mod_key,
            row.stat_mod_val
        ),
        (None, None, None, None)
    );
}

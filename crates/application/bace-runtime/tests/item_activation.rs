//! Audit the direct-use candidates in the approved full native pack.
//! Checks real item gestures, component suppression, effect masks and held costs.
use bace_magic::{MagicDamageEquipment, MagicDamagePreparation, prepare_magic_damage_profile};
use bace_runtime::{
    region_activation::RegionAssetManifest,
    server_magic_assets::{ServerMagicAssets, ServerMagicWork},
};
use bace_storage_codec::{PackKey, PackLookup};
use bace_types::EntityId;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

#[test]
#[ignore = "requires approved DATs and accepted full native pack"]
fn targeted_item_spell_sources_have_mana_and_distinct_use_masks() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let pack = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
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
    let mut assets = ServerMagicAssets::open(&manifest).unwrap();
    let mut direct = bace_runtime::staff_native_magic::StaffNativeMagicAssets::open(
        &manifest,
        generation.clone(),
    )
    .unwrap();
    let mut unavailable = BTreeMap::<(u32, String), Vec<u32>>::new();
    let mut compatible = 0;
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 1,
            id: 1,
        })
        .unwrap()
    else {
        panic!("missing human template")
    };
    let actor = Arc::new(bace_content_tools::decode(record.bytes()).unwrap());
    let mut cursor = Some(PackKey {
        namespace: 0,
        id: u64::MAX,
    });
    let mut masks = BTreeMap::new();
    let mut gestures = BTreeMap::new();
    let mut spells = BTreeMap::<u32, Vec<u32>>::new();
    let mut costs = 0;
    // Player_Use.HandleActionUseWithTarget requires a SpellDID source.
    // Only a nonempty high word in ItemUseable specifies a target mask.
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
            let int = |id| {
                item.properties
                    .ints
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.value)
            };
            let data = |id| {
                item.properties
                    .data_ids
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.value)
            };
            let Some(spell) = data(28).filter(|id| *id != 0) else {
                continue;
            };
            let mask = int(16).unwrap_or(0) as u32;
            if mask >> 16 == 0 {
                continue;
            }
            assert_eq!(item.weenie_type, 35);
            assert_eq!(int(9), Some(0x01000000));
            assert!(int(106).is_some_and(|value| value >= 0));
            let current = int(107).unwrap();
            assert!((0..=int(108).unwrap()).contains(&current));
            *masks.entry(mask).or_insert(0) += 1;
            *gestures.entry(data(27).unwrap_or(0)).or_insert(0) += 1;
            spells.entry(spell).or_default().push(item.weenie_id);
            let PackLookup::Record(row) = generation
                .lookup(PackKey {
                    namespace: 38,
                    id: u64::from(spell),
                })
                .unwrap()
            else {
                panic!("spell row")
            };
            let bace_content::WorldRecordV1::Spell(row) =
                bace_content_tools::decode_world_record(row.bytes()).unwrap()
            else {
                panic!("spell definition")
            };
            let work = bace_runtime::staff_native_magic::StaffNativeMagicWork {
                token: 1,
                binding: bace_gameplay_api::CharacterBinding {
                    actor: EntityId(2),
                    session: bace_gameplay_api::SessionId(3),
                    account: bace_types::AccountId(4),
                },
                expected_character_revision: 1,
                source: actor.clone(),
                account_cp1252: b"Fixture".to_vec(),
                top_level_templates: vec![],
                row: Arc::from(row),
            };
            let gesture = data(27).unwrap_or(0);
            match direct.prepare_cast(&work, Some(gesture)) {
                Ok(program) => {
                    let d = &program.definition;
                    assert_eq!(d.spell.spell.id, spell);
                    assert_eq!(d.spell.gestures.len(), 1);
                    let g = &d.spell.gestures[0];
                    if gesture != 0 {
                        assert_eq!(g.gesture.motion, gesture);
                    }
                    assert!(
                        g.motion_chain
                            .as_ref()
                            .is_some_and(|m| m.is_rootless() && m.stop_chain().is_some())
                    );
                    assert!(
                        d.spell.components.is_empty() && d.spell.component_modifiers.is_empty()
                    );
                    // ACE 47edade3 Player_Magic.IsInvalidTarget checks
                    // NonComponentTargetType separately for Item Enchantment.
                    // TargetType on the caster itself still requires a creature.
                    if d.target_mask != 16 {
                        use bace_magic::{MagicSchool, ProjectileShape, SpellEffect};
                        assert_eq!(int(94), Some(16));
                        match (
                            item.weenie_id,
                            spell,
                            mask,
                            d.target_mask,
                            d.spell.spell.school,
                            &d.spell.spell.effect,
                        ) {
                            (
                                37540,
                                4264,
                                0x600004,
                                0,
                                MagicSchool::War,
                                SpellEffect::Projectile(p),
                            ) => {
                                assert_eq!(
                                    (p.template, p.shape, p.count),
                                    (37159, ProjectileShape::Bolt, 1)
                                );
                            }
                            (
                                53332 | 53334,
                                6320,
                                0x600008,
                                0,
                                MagicSchool::Void,
                                SpellEffect::Projectile(p),
                            ) => {
                                assert_eq!(
                                    (p.template, p.shape, p.count),
                                    (43344, ProjectileShape::Ring, 9)
                                );
                                assert_eq!((p.dimensions, p.spread_degrees), ([9, 1, 1], 360.));
                            }
                            (
                                36229,
                                2100,
                                0x600004,
                                6,
                                MagicSchool::Item,
                                SpellEffect::Enchantment(spec),
                            ) => {
                                assert_eq!(
                                    (spec.category, spec.stat_key, spec.value),
                                    (161, 28, -220.)
                                );
                            }
                            other => panic!("unexpected item cast: {other:?}"),
                        }
                    }
                    if d.supports_creature_activation() {
                        compatible += 1;
                    } else {
                        unavailable
                            .entry((spell, "target mask".into()))
                            .or_default()
                            .push(item.weenie_id);
                    }
                }
                Err(error) => unavailable
                    .entry((spell, error))
                    .or_default()
                    .push(item.weenie_id),
            }
            if let Some(cost) = int(117) {
                assert!(cost > 0);
                costs += 1;
            }
            // Model the item when equipped. A contained source is absent
            // from this list and cannot supply the held-wand override.
            let profile = prepare_magic_damage_profile(MagicDamagePreparation {
                player: true,
                weenie: &actor,
                equipment: &[MagicDamageEquipment {
                    entity: item.weenie_id,
                    revision: 1,
                    location: 0x01000000,
                    level: None,
                    weenie: &item,
                }],
                skills: &[],
                base_attributes: [0; 6],
                base_shield_skill: 0,
            })
            .unwrap();
            assert_eq!(
                profile.wand_spell_cost,
                Some((spell, int(117).unwrap_or(0) as u32))
            );
        }
    }
    assert_eq!(
        masks,
        BTreeMap::from([(0x600004, 95), (0x600008, 25), (0x0a0004, 13)])
    );
    assert_eq!(
        gestures,
        BTreeMap::from([(0, 38), (0x400000e1, 92), (0x400000e0, 2), (0x40000031, 1)])
    );
    assert!(unavailable.is_empty(), "{unavailable:?}");
    assert_eq!(compatible, 133);
    assert_eq!(costs, 84);
    assert_eq!(spells.len(), 86);
    // Probe only the shared spell effect and projectile assets. Instant
    // preparation deliberately does not test item gestures or payment.
    for spell in spells.into_keys() {
        let work = ServerMagicWork {
            token: 1,
            actor: EntityId(2),
            source_revision: 0,
            source: actor.clone(),
            generation: generation.clone(),
            spell,
            instant: true,
            motion: None,
        };
        let prepared = assets.prepare(&work).unwrap();
        assert_eq!(prepared.spell.definition.spell.spell.id, spell);
    }
}

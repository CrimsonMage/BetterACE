use super::Catalog;
use bace_content::*;
use std::sync::atomic::AtomicBool;
fn source() -> RecipeRowV1 {
    RecipeRowV1 {
        id: 1,
        unknown_1: 0,
        skill: 28,
        difficulty: 100,
        salvage_type: 1,
        success_w_c_i_d: 0,
        success_amount: 0,
        success_message: Some("success".into()),
        fail_w_c_i_d: 0,
        fail_amount: 0,
        fail_message: None,
        success_destroy_source_chance: 0.0,
        success_destroy_source_amount: 0,
        success_destroy_source_message: None,
        success_destroy_target_chance: 0.0,
        success_destroy_target_amount: 0,
        success_destroy_target_message: None,
        fail_destroy_source_chance: 0.0,
        fail_destroy_source_amount: 0,
        fail_destroy_source_message: None,
        fail_destroy_target_chance: 0.0,
        fail_destroy_target_amount: 0,
        fail_destroy_target_message: None,
        data_id: 0,
        last_modified: String::new(),
    }
}

fn item(id: u32) -> WeenieV1 {
    WeenieV1 {
        schema_version: 1,
        weenie_id: id,
        class_name: format!("craft_{id}"),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    }
}
#[test]
fn accepted_base_pack_joins_exact_recipe_rows_with_nonzero_domain_revision() {
    let source_item = item(20);
    let target = item(30);
    let unrelated = item(40);
    let rows = vec![
        WorldRecordV1::CookBook(CookBookRowV1 {
            last_modified: String::new(),
            id: 1,
            recipe_id: 1,
            source_w_c_i_d: 20,
            target_w_c_i_d: 30,
        }),
        WorldRecordV1::Recipe(source()),
        WorldRecordV1::RecipeMod(RecipeModRowV1 {
            id: 7,
            recipe_id: 1,
            executes_on_success: true,
            health: 0,
            stamina: 0,
            mana: 0,
            unknown_7: false,
            data_id: 0x38000011,
            unknown_9: 0,
            instance_id: 0,
        }),
    ];
    let directory = tempfile::tempdir().unwrap();
    let built = bace_content_tools::build_world_pack(
        &[source_item.clone(), target.clone(), unrelated.clone()],
        &rows,
        directory.path(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let manifest = bace_storage_codec::load_manifest(&built.manifest, Default::default()).unwrap();
    let generation = manifest.open(directory.path(), Default::default()).unwrap();
    let expected_revision = generation.revision().checked_add(1).unwrap();
    let catalog = Catalog::load(&generation).unwrap();
    let prepared = catalog.prepare(&source_item, &target).unwrap();
    assert_eq!(prepared.recipe.revision, expected_revision);
    assert_eq!(prepared.recipe.success.mutations.len(), 1);
    assert!(matches!(
        prepared.recipe.success.mutations[0].kind,
        bace_crafting::MutationKind::Script(0x38000011)
    ));
    assert!(catalog.prepare(&source_item, &unrelated).is_err());
    assert!(catalog.matches_generation(&generation));
    let mut changed = source();
    changed.difficulty = 200;
    let delta = bace_storage_codec::compile_pack(
        directory.path(),
        [Ok(bace_storage_codec::PackRecord {
            key: bace_storage_codec::PackKey {
                namespace: 24,
                id: 1,
            },
            schema: 1,
            value: Some(
                bace_content_tools::compile_world_record(&WorldRecordV1::Recipe(changed)).unwrap(),
            ),
        })],
        Default::default(),
    )
    .unwrap();
    let mut next = manifest;
    next.generation += 1;
    next.deltas.push(delta);
    let updated = next.open(directory.path(), Default::default()).unwrap();
    assert!(!catalog.matches_generation(&updated));
    let new_catalog = Catalog::load(&updated).unwrap();
    assert_eq!(prepared.recipe.proficiency, Some((28, 100)));
    assert_eq!(
        new_catalog
            .prepare(&source_item, &target)
            .unwrap()
            .recipe
            .proficiency,
        Some((28, 200))
    );
}

#[test]
#[ignore = "requires the pinned v0.9.295 complete BACE_WORLD_MANIFEST"]
fn complete_recipe_tables() {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let catalog = Catalog::load(&generation).unwrap();
    assert_eq!(catalog.recipes.len(), 7272);
    assert_eq!(catalog.cookbook.len(), 44745);
    assert_eq!(catalog.cookbook[&(4747, 753)], 0);
    assert_eq!(catalog.cookbook[&(19402, 19515)], 3618);
    let mut totals = [0usize; 13];
    for r in catalog.rows.values() {
        for (n, len) in totals.iter_mut().zip([
            r.mods.len(),
            r.bool_mods.len(),
            r.did_mods.len(),
            r.float_mods.len(),
            r.iid_mods.len(),
            r.int_mods.len(),
            r.string_mods.len(),
            r.bool_requirements.len(),
            r.did_requirements.len(),
            r.float_requirements.len(),
            r.iid_requirements.len(),
            r.int_requirements.len(),
            r.string_requirements.len(),
        ]) {
            *n += len;
        }
    }
    assert_eq!(
        totals,
        [1479, 13, 993, 501, 491, 526, 874, 5, 4, 2, 2, 856, 7]
    );
    let mut tinkers = 0;
    for recipe in catalog
        .recipes
        .values()
        .filter(|r| matches!(r.salvage_type, 1 | 2))
    {
        let prepared = catalog.prepare_id(recipe.id).unwrap();
        assert_eq!(prepared.source.id, recipe.id);
        tinkers += 1;
    }
    assert_eq!(tinkers, 102);
    let mut ammo_ids = std::collections::BTreeSet::new();
    for (&(source, target), &id) in &catalog.cookbook {
        let row = &catalog.recipes[&id];
        if row.skill != 37 || row.success_w_c_i_d == 0 {
            continue;
        }
        let super::PackLookup::Record(record) = generation
            .lookup(super::PackKey {
                namespace: 1,
                id: u64::from(row.success_w_c_i_d),
            })
            .unwrap()
        else {
            continue;
        };
        if bace_content_tools::decode(record.bytes())
            .unwrap()
            .weenie_type
            != 5
        {
            continue;
        }
        let (recipe, template) = catalog
            .ammunition(&generation, source, target)
            .unwrap()
            .unwrap();
        let count = if matches!(id, 4470 | 4472) { 4 } else { 1 };
        let ids = (0x80000001..0x80000001 + count).collect::<Vec<_>>();
        let (bound, entities) = catalog
            .bind_ammunition(recipe, &template, bace_types::EntityId(1), &ids)
            .unwrap_or_else(|e| panic!("recipe {id}: {e}"));
        assert_eq!(bound.recipe.ammunition.len(), count as usize);
        for (entity, stack) in entities.iter().zip(&bound.recipe.ammunition) {
            assert_eq!(
                (entity.state.weenie_id, stack.amount),
                (row.success_w_c_i_d, row.success_amount / count)
            );
            assert_eq!(bound.recipe.proficiency, Some((37, row.difficulty)));
            for (key, expected) in [
                (12, stack.amount),
                (5, stack.amount * stack.unit_burden),
                (19, stack.amount * stack.unit_value),
            ] {
                assert_eq!(
                    entity
                        .state
                        .properties
                        .ints
                        .iter()
                        .find(|p| p.id == key)
                        .unwrap()
                        .value,
                    expected as i32
                );
            }
        }
        ammo_ids.insert(id);
    }
    assert_eq!(ammo_ids.len(), 315);

    // ACE World v0.9.295. Specialization is a requirement on the result,
    // independent of the Fletching difficulty of the crafting attempt.
    for (head, outputs, expected) in [
        (
            44070,
            [43952, 43958, 43955],
            [(2, 37, 250), (2, 47, 250), (0, 0, 0), (0, 0, 0)],
        ),
        (
            44069,
            [43942, 43957, 43954],
            [(2, 37, 350), (2, 47, 290), (0, 0, 0), (0, 0, 0)],
        ),
        (
            44068,
            [43951, 43956, 43953],
            [(8, 37, 3), (2, 37, 375), (2, 47, 300), (0, 0, 0)],
        ),
    ] {
        for (shaft, output) in [4585, 5339, 15296].into_iter().zip(outputs) {
            let recipe = &catalog.recipes[&catalog.cookbook[&(head, shaft)]];
            assert_eq!((recipe.skill, recipe.success_w_c_i_d), (37, output));
            let super::PackLookup::Record(record) = generation
                .lookup(super::PackKey {
                    namespace: 1,
                    id: u64::from(output),
                })
                .unwrap()
            else {
                panic!("missing ammunition {output}")
            };
            let ammo = bace_content_tools::decode(record.bytes()).unwrap();
            let policy =
                crate::player_assets::prepare_wield_policy(bace_types::EntityId(1), &ammo, 1);
            assert_eq!(
                policy.criteria.map(|c| (c.kind, c.key, c.difficulty)),
                expected
            );
        }
    }
}

// ACE-World v0.9.295 RecipeRequirementsInt 387 and 556. The retail
// "Armor Cleaving" appraisal marker is independent of front-arc Cleave.
#[test]
#[ignore = "requires the pinned v0.9.295 complete BACE_WORLD_MANIFEST"]
fn armor_cleaving_templates_have_no_rend_or_workmanship_for_sunstone() {
    use bace_crafting::{Participant, PropertyValue, RequirementComparison};
    use bace_storage_codec::{PackKey, PackLookup};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let catalog = Catalog::load(&generation).unwrap();
    for id in [3865, 8013] {
        let recipe = catalog.prepare_id(id).unwrap().recipe;
        assert!(recipe.requirements.iter().any(|r| {
            r.participant == Participant::Target
                && r.key.id == 105
                && r.comparison == RequirementComparison::AtLeast
                && r.value == PropertyValue::Int(1)
        }));
    }
    let mut cursor = Some(PackKey {
        namespace: 0,
        id: u64::MAX,
    });
    let mut count = 0;
    'templates: loop {
        let batch = generation.scan(cursor, 256).unwrap();
        if batch.is_empty() {
            break;
        }
        for (key, record) in batch {
            cursor = Some(key);
            if key.namespace != 1 {
                break 'templates;
            }
            let PackLookup::Record(record) = record else {
                continue;
            };
            let w = bace_content_tools::decode(record.bytes()).unwrap();
            if w.properties.floats.iter().any(|p| p.id == 155) {
                count += 1;
                for p in &w.properties.ints {
                    if matches!(p.id, 179 | 303..=306) {
                        assert_eq!(p.value & 4, 0, "Armor Rending on WCID {}", w.weenie_id);
                    }
                    if p.id == 105 {
                        assert!(p.value < 1, "tinkerable WCID {}", w.weenie_id);
                    }
                }
            }
        }
    }
    assert_eq!(count, 248);
}

fn load(rows: &[WorldRecordV1]) -> Result<Catalog, String> {
    let directory = tempfile::tempdir().unwrap();
    let built = bace_content_tools::build_world_pack(
        &[item(20), item(30)],
        rows,
        directory.path(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let manifest = bace_storage_codec::load_manifest(&built.manifest, Default::default()).unwrap();
    let generation = manifest.open(directory.path(), Default::default()).unwrap();
    Catalog::load(&generation)
}

fn mapping(id: u32, recipe_id: u32) -> WorldRecordV1 {
    WorldRecordV1::CookBook(CookBookRowV1 {
        id,
        recipe_id,
        source_w_c_i_d: 20,
        target_w_c_i_d: 30,
        last_modified: String::new(),
    })
}

#[test]
fn cookbook_uses_first_primary_key_even_when_its_recipe_id_is_larger() {
    // ACE WorldDatabaseWithEntityCache.GetAllCookbooks accepts the first
    // mapping. Neither source insertion order nor recipe ID is the pack key.
    let mut first = source();
    first.id = 2;
    let rows = [
        mapping(30458, 1),
        mapping(30360, 2),
        WorldRecordV1::Recipe(source()),
        WorldRecordV1::Recipe(first),
        WorldRecordV1::RecipeMod(RecipeModRowV1 {
            id: 701,
            recipe_id: 2,
            executes_on_success: false,
            health: 0,
            stamina: 0,
            mana: 0,
            unknown_7: false,
            data_id: 0,
            unknown_9: 0,
            instance_id: 0,
        }),
        WorldRecordV1::RecipeModsInt(RecipeModsIntRowV1 {
            id: 9,
            recipe_mod_id: 701,
            index: 0,
            stat: 19,
            value: 42,
            r#enum: 1,
            source: 0,
        }),
        WorldRecordV1::RecipeRequirementsBool(RecipeRequirementsBoolRowV1 {
            id: 9,
            recipe_id: 2,
            index: 0,
            stat: 1,
            value: true,
            r#enum: 4,
            message: Some("target requirement".into()),
        }),
    ];
    let catalog = load(&rows).unwrap();
    let prepared = catalog.prepare(&item(20), &item(30)).unwrap();
    assert_eq!(prepared.recipe.id, 2);
    assert_eq!(
        prepared.requirement_messages,
        [Some("target requirement".into())]
    );
    assert_eq!(prepared.recipe.failure.mutations.len(), 1);
    assert!(prepared.recipe.success.mutations.is_empty());
    let other = catalog.prepare_id(1).unwrap();
    assert!(other.recipe.failure.mutations.is_empty());
    assert!(other.recipe.requirements.is_empty());
}

#[test]
fn orphaned_recipe_rows_reject_the_candidate_instead_of_dropping_constraints() {
    let recipe = WorldRecordV1::Recipe(source());
    for orphan in [
        mapping(1, 2),
        WorldRecordV1::RecipeModsInt(RecipeModsIntRowV1 {
            id: 1,
            recipe_mod_id: 1,
            index: 0,
            stat: 19,
            value: 50,
            r#enum: 1,
            source: 0,
        }),
        WorldRecordV1::RecipeRequirementsInt(RecipeRequirementsIntRowV1 {
            id: 1,
            recipe_id: 2,
            index: 0,
            stat: 19,
            value: 50,
            r#enum: 4,
            message: None,
        }),
    ] {
        assert!(load(&[recipe.clone(), orphan]).is_err());
    }
}

// ACE-World v0.9.295 CookBook 14722–14735, 30638–30642 and later additions.
// WCID 9295 extracts the matching key from a storage ring.
#[test]
#[ignore = "requires the full accepted BACE_WORLD_MANIFEST"]
fn approved_keyring_recipes_preserve_key_and_charge_counts() {
    use bace_crafting::{KeyringAction, PropertyKey, PropertyKind, PropertyValue};
    use bace_storage_codec::{PackKey, PackLookup};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let catalog = Catalog::load(&generation).unwrap();
    let template = |id| {
        let PackLookup::Record(r) = generation.lookup(PackKey { namespace: 1, id }).unwrap() else {
            panic!("missing {id}")
        };
        bace_content_tools::decode(r.bytes()).unwrap()
    };
    let property = |id| PropertyKey {
        kind: PropertyKind::Int,
        id,
    };
    for (ring, key) in [
        (23194, 6876),
        (23195, 9289),
        (23196, 9293),
        (23197, 9294),
        (23198, 23094),
        (23199, 23095),
        (24887, 24477),
        (31826, 30814),
        (34960, 34961),
        (42347, 38456),
        (48954, 48746),
    ] {
        let insert = catalog
            .prepare(&template(ring), &template(key))
            .unwrap_or_else(|e| panic!("insert {ring}: {e}"));
        assert_eq!(insert.recipe.keyring, Some(KeyringAction::Insert));
        let (id, result) = catalog
            .ammunition(&generation, 9295, ring as u32)
            .unwrap()
            .unwrap();
        let (extract, created) = catalog
            .bind_ammunition(id, &result, bace_types::EntityId(1), &[0x8000_0001])
            .unwrap_or_else(|e| panic!("extract {ring}: {e}"));
        assert_eq!(extract.recipe.keyring, Some(KeyringAction::Extract));
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].state.weenie_id, key as u32);
        assert_eq!(created[0].state.weenie_type, 22);
        let stack = extract.recipe.ammunition[0];
        assert_eq!(
            (stack.amount, stack.maximum, stack.structure),
            (1, 1, Some(1))
        );
        use bace_crafting::{ChanceInput, CraftContext, CraftItem, propose_craft, quote_craft};
        let mut ctx = CraftContext {
            actor: 1,
            actor_revision: 1,
            operation_id: [1; 16],
            character_random_id: [2; 16],
            busy: false,
            peace_mode: true,
            properties: Default::default(),
            chance: ChanceInput {
                skill: 0,
                trained: false,
                lum_craft: 0,
                tool_workmanship: 0.,
                target_workmanship: 0.,
                material: 0,
                times_tinkered: 0,
                imbue: false,
                imbue_augmentation: false,
                foolproof: false,
            },
        };
        let root = bace_random::RandomRoot::new([7; 32], 1).unwrap();
        let input = |id, w: &WeenieV1| CraftItem {
            id,
            owner: 1,
            revision: 1,
            stack: 1,
            equipped: false,
            in_trade: false,
            reserved: false,
            times_tinkered: 0,
            tinker_log: vec![],
            properties: crate::crafting_saves::crafting_properties(&w.properties),
        };
        let mut storage = input(2, &template(ring));
        let one = input(3, &template(key));
        let tool = input(4, &template(9295));
        assert!(quote_craft(&ctx, &tool, &storage, &extract.recipe, 1, 5).is_err());
        storage
            .properties
            .insert(property(193), PropertyValue::Int(24));
        assert!(quote_craft(&ctx, &storage, &one, &insert.recipe, 1, 5).is_err());
        storage.properties.remove(&property(193));
        storage
            .properties
            .insert(property(92), PropertyValue::Int(1));
        let quote = quote_craft(&ctx, &storage, &one, &insert.recipe, 1, 5).unwrap();
        let added = propose_craft(&ctx, &storage, &one, &insert.recipe, &quote, 2, &root).unwrap();
        assert!(added.success && added.target_after.is_none());
        let filled = added.source_after.unwrap();
        assert_eq!(filled.properties[&property(193)], PropertyValue::Int(1));
        assert_eq!(filled.properties[&property(92)], PropertyValue::Int(0));
        ctx.operation_id = [3; 16];
        assert!(quote_craft(&ctx, &filled, &one, &insert.recipe, 1, 5).is_err());
        let quote = quote_craft(&ctx, &tool, &filled, &extract.recipe, 1, 5).unwrap();
        let removed =
            propose_craft(&ctx, &tool, &filled, &extract.recipe, &quote, 2, &root).unwrap();
        assert_eq!(removed.outputs, [stack]);
        assert_eq!(removed.source_after.as_ref(), Some(&tool));
        let empty = removed.target_after.unwrap();
        assert_eq!(empty.properties[&property(193)], PropertyValue::Int(0));
        assert_eq!(empty.properties[&property(92)], PropertyValue::Int(0));
        assert!(quote_craft(&ctx, &tool, &empty, &extract.recipe, 1, 5).is_err());
    }
}

#[test]
#[ignore = "requires the pinned v0.9.295 complete BACE_WORLD_MANIFEST"]
fn approved_trade_skill_pairs_bind_both_authored_results() {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let catalog = Catalog::load(&generation).unwrap();
    let mut player = item(1);
    player.properties.strings.push(Property {
        id: 1,
        value: "Baker".into(),
    });
    let mut pairs = [0; 3];
    let mut failure_items = [0; 3];
    let mut errors = std::collections::BTreeMap::new();
    for (&(source, target), id) in &catalog.cookbook {
        let row = &catalog.recipes[id];
        if !matches!(row.skill, 37..=39) || row.salvage_type != 0 {
            continue;
        }
        let index = (row.skill - 37) as usize;
        pairs[index] += 1;
        failure_items[index] += usize::from(row.fail_w_c_i_d != 0);
        let bound = catalog.plan(&generation, source, target).and_then(|plan| {
            let ids = (0x8000_0001..).take(plan.count()).collect::<Vec<_>>();
            catalog.bind(
                plan,
                &item(source),
                &item(target),
                bace_types::EntityId(0x5000_0001),
                &player,
                &ids,
            )
        });
        let (native, items) = match bound {
            Ok(v) => v,
            Err(err) => {
                errors.entry(err).or_insert((source, target, *id));
                continue;
            }
        };
        assert_eq!(native.source.id, *id);
        assert_eq!(native.recipe.has_difficulty(), row.difficulty != 0);
        if let Some(trade) = &native.recipe.trade {
            for (success, expected) in [(true, row.success_w_c_i_d), (false, row.fail_w_c_i_d)] {
                let outputs = trade.selected(success);
                assert_eq!(outputs.len(), usize::from(expected != 0));
                for output in outputs {
                    let item = items.iter().find(|i| i.object_id == output.id).unwrap();
                    assert_eq!(item.state.weenie_id, expected);
                    assert_eq!(output.template, expected);
                    if matches!(*id, 291..=293) {
                        assert!(
                            item.state
                                .properties
                                .strings
                                .iter()
                                .any(|p| p.id == 25 && p.value == "Baker")
                        );
                    }
                }
            }
        } else {
            assert_eq!(row.skill, 37);
            if *id == 7056 {
                assert_eq!(
                    native
                        .recipe
                        .ammunition
                        .iter()
                        .map(|s| s.amount)
                        .collect::<Vec<_>>(),
                    [1000, 1000, 500]
                );
            }
            assert_eq!(row.fail_w_c_i_d, 0);
            assert!(!items.is_empty());
            assert!(
                items
                    .iter()
                    .all(|i| i.state.weenie_id == row.success_w_c_i_d)
            );
        }
    }
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(pairs, [610, 501, 7007]);
    assert_eq!(failure_items, [6, 6, 3345]);
}

#[test]
#[ignore = "requires the pinned v0.9.295 complete BACE_WORLD_MANIFEST"]
fn craft_creator_and_activation_follow_ace_result_rules() {
    // Patches 2779 (mod 249) combines CopyFromSourceToResult String25
    // and IID31. RecipeManager uses the player's name and authenticated GUID.
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let catalog = Catalog::load(&generation).unwrap();
    let mut player = item(1);
    player.properties.strings.push(Property {
        id: 1,
        value: "Baker".into(),
    });
    let (&(source, target), _) = catalog
        .cookbook
        .iter()
        .find(|(_, id)| **id == 2779)
        .unwrap();
    let plan = catalog.plan(&generation, source, target).unwrap();
    let (native, products) = catalog
        .bind(
            plan,
            &item(source),
            &item(target),
            bace_types::EntityId(0x5000_0001),
            &player,
            &[0x8000_0001],
        )
        .unwrap();
    assert_eq!(native.source.id, 2779);
    assert_eq!(products.len(), 1);
    let gorget = &products[0].state;
    assert_eq!(gorget.weenie_id, 19586);
    assert!(
        gorget
            .properties
            .strings
            .iter()
            .any(|p| p.id == 25 && p.value == "Baker")
    );
    assert!(
        gorget
            .properties
            .instance_ids
            .iter()
            .any(|p| p.id == 31 && p.value == 0x5000_0001)
    );
    assert!(!gorget.properties.instance_ids.iter().any(|p| p.id == 38));
}

#[test]
fn craft_creator_and_activation_apply_only_to_selected_result() {
    use bace_crafting::{NativeRecipeRows, craft_result_template};
    let recipe = RecipeRowV1 {
        success_w_c_i_d: 2,
        fail_w_c_i_d: 3,
        ..source()
    };
    let mut actor = item(1);
    actor.properties.strings.extend([
        Property {
            id: 1,
            value: "Player".into(),
        },
        Property {
            id: 25,
            value: "Artisan".into(),
        },
    ]);
    let rows = NativeRecipeRows {
        string_mods: &[RecipeModsStringRowV1 {
            id: 243,
            recipe_mod_id: 249,
            index: 3,
            stat: 25,
            value: None,
            r#enum: 4,
            source: 1,
        }],
        iid_mods: &[31, 38].map(|stat| RecipeModsIIDRowV1 {
            id: stat as u32,
            recipe_mod_id: 249,
            index: 3,
            stat,
            value: 0,
            r#enum: 4,
            source: 1,
        }),
        ..Default::default()
    };
    let guid = 0x5000_0001;
    let mut result = item(2);
    assert!(craft_result_template(&recipe, &rows, true, 0, &actor, &mut result).is_err());
    assert_eq!(result, item(2));
    let creator = craft_result_template(&recipe, &rows, true, guid, &actor, &mut result).unwrap();
    assert_eq!(creator.as_deref(), Some("Artisan"));
    assert_eq!(
        result.properties.strings,
        [Property {
            id: 25,
            value: "Artisan".into()
        }]
    );
    assert_eq!(
        result.properties.instance_ids,
        [31, 38].map(|id| Property { id, value: guid })
    );
    let mut failure = item(3);
    assert_eq!(
        craft_result_template(&recipe, &rows, false, guid, &actor, &mut failure),
        Ok(None)
    );
    assert_eq!(failure, item(3));
}

mod equipment;

//! ACE-World v0.9.295, Gem of Spectral Force, recipe 9125.
//! ACE 47edade3 RecipeManager.GetTargetMod, ModifyInt, ModifyString,
//! ModifyInstanceIDRuleSet and ModifyDataID. Companion compiled C# vectors
//! in recipe_modifications.tsv cover individual operations.
use super::common::*;
use bace_content::*;
use bace_crafting::*;
use bace_random::RandomRoot;

fn object(id: u32, kind: u32, stat: u32, value: i32) -> WeenieV1 {
    let mut obj = WeenieV1 {
        schema_version: 1,
        weenie_id: id,
        class_name: "fixture".into(),
        weenie_type: kind,
        last_modified: None,
        properties: Default::default(),
    };
    obj.properties.ints.push(Property { id: stat, value });
    obj
}

fn spectral_force(
    tool: &WeenieV1,
    target: &WeenieV1,
    stat: i32,
) -> Result<NativeRecipe, CraftError> {
    let row = RecipeRowV1 {
        id: 9125,
        skill: 0,
        difficulty: 0,
        salvage_type: 0,
        success_amount: 1,
        fail_amount: 1,
        success_destroy_source_chance: 1.0,
        success_destroy_source_amount: 1,
        ..source()
    };
    let mods = RecipeModRowV1 {
        id: 1505,
        recipe_id: 9125,
        executes_on_success: true,
        health: 0,
        stamina: 0,
        mana: 0,
        unknown_7: false,
        data_id: 0,
        unknown_9: 0,
        instance_id: 0,
    };
    let rows = NativeRecipeRows {
        mods: &[mods],
        int_mods: &[
            RecipeModsIntRowV1 {
                id: 514,
                recipe_mod_id: 1505,
                index: 0,
                stat,
                value: 1,
                r#enum: 2,
                source: 1,
            },
            RecipeModsIntRowV1 {
                id: 515,
                recipe_mod_id: 1505,
                index: 0,
                stat: 311,
                value: 1,
                r#enum: 8,
                source: 1,
            },
        ],
        iid_mods: &[RecipeModsIIDRowV1 {
            id: 485,
            recipe_mod_id: 1505,
            index: 3,
            stat: 38,
            value: 0,
            r#enum: 3,
            source: 0,
        }],
        string_mods: &[RecipeModsStringRowV1 {
            id: 879,
            recipe_mod_id: 1505,
            index: 3,
            stat: 25,
            value: None,
            r#enum: 3,
            source: 0,
        }],
        did_mods: &[RecipeModsDIDRowV1 {
            id: 992,
            recipe_mod_id: 1505,
            index: 0,
            stat: 50,
            value: 100689501,
            r#enum: 1,
            source: 1,
        }],
        int_requirements: &[
            RecipeRequirementsIntRowV1 {
                id: 937,
                recipe_id: 9125,
                index: 0,
                stat: 105,
                value: 1,
                r#enum: 2,
                message: None,
            },
            RecipeRequirementsIntRowV1 {
                id: 938,
                recipe_id: 9125,
                index: 0,
                stat: 311,
                value: 1,
                r#enum: 10,
                message: Some("This item has already been imbued!".into()),
            },
        ],
        ..Default::default()
    };
    prepare_equipment_recipe(&row, 1, rows, tool, target)
}

#[test]
fn equipment_recipe_uses_actor_and_preserves_unrelated_bits_and_tinkers() {
    let recipe =
        spectral_force(&object(35492, 44, 94, 33025), &object(53308, 6, 1, 1), 44).unwrap();
    let mut actor = context();
    actor.chance.foolproof = false;
    actor.chance.trained = false;
    actor.chance.skill = 0;
    actor.chance.times_tinkered = 10;
    let mut tool = item(2);
    tool.stack = 2;
    let mut axe = item(3);
    axe.properties = parse("I:44:74;I:105:8;I:171:10;I:311:4;S:1:Stormwood");
    axe.times_tinkered = 10;
    let quote = quote_craft(&actor, &tool, &axe, &recipe.recipe, 1, 30).unwrap();
    assert_eq!(quote.chance().probability, 1.0);
    let random = RandomRoot::new([5; 32], 1).unwrap();
    let run = || propose_craft(&actor, &tool, &axe, &recipe.recipe, &quote, 2, &random).unwrap();
    let result = run();
    assert_eq!(result, run());
    assert!(result.success && result.outputs.is_empty() && result.valid_outputs());
    assert_eq!(result.source_after.unwrap().stack, 1);
    let modified = result.target_after.unwrap();
    assert_eq!(
        (modified.id, modified.revision, modified.times_tinkered),
        (3, 2, 10)
    );
    assert_eq!(
        modified.properties,
        parse("I:44:75;I:105:8;I:171:10;I:311:5;S:1:Stormwood;S:25:item1;G:38:1;D:50:100689501")
    );
    assert_eq!(
        recipe
            .requirement_failure_message(&actor, &tool, &modified)
            .unwrap(),
        Some("This item has already been imbued!")
    );
    assert_eq!(
        quote_craft(&actor, &tool, &modified, &recipe.recipe, 3, 30),
        Err(CraftError::Requirement)
    );
}

#[test]
fn equipment_recipe_rejects_wrong_mask_stacked_targets_and_other_owner_properties() {
    let gem = object(35492, 44, 94, 33025);
    let mut armor = object(35, 2, 1, 2);
    assert_eq!(
        spectral_force(&gem, &armor, 44),
        Err(CraftError::Unsupported)
    );
    armor.properties.ints[0].value = 1;
    assert_eq!(
        spectral_force(&gem, &armor, 19),
        Err(CraftError::Unsupported)
    );
    armor.properties.ints.push(Property { id: 11, value: 10 });
    assert_eq!(
        spectral_force(&gem, &armor, 44),
        Err(CraftError::Unsupported)
    );
}

#[test]
fn equipment_recipe_fallback_requires_retainable_or_ivoryable_item() {
    let mut item = object(10, 6, 1, 1);
    let choose =
        |tool, item: &WeenieV1| select_equipment_recipe(&object(tool, 44, 94, 35215), item);
    assert_eq!(choose(30092, &item), None);
    item.properties.bools.push(Property {
        id: 99,
        value: true,
    });
    assert_eq!(choose(30092, &item), Some(9069));
    assert_eq!(choose(21055, &item), Some(3977));
    assert_eq!(choose(21059, &item), Some(4426));
    assert_eq!(choose(43946, &item), None);
    item.properties.bools.push(Property {
        id: 69,
        value: false,
    });
    assert_eq!(choose(30093, &item), None);
    item.properties.ints.push(Property { id: 131, value: 61 });
    assert_eq!(choose(30093, &item), Some(9070));
    item.properties.bools.push(Property {
        id: 91,
        value: true,
    });
    assert_eq!(choose(30093, &item), None);
    assert_eq!(choose(43946, &item), Some(8003));
    item.weenie_type = 38;
    assert_eq!(choose(43946, &item), None);
}

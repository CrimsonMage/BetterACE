//! Recipe 312 (Cooking) and recipe 16 (Alchemy) shapes from ACE World 0.9.295.
use super::*;
use bace_content::{RecipeModRowV1, RecipeRowV1};
const SUCCESS: EntityId = EntityId(0x8000_01a0);
const FAILURE: EntityId = EntityId(0x8000_01a1);
fn inputs(skill: u32, difficulty: u32, cost: i32) -> (CraftContext, PreparedRecipe) {
    let mut ctx = context();
    ctx.chance.foolproof = false;
    ctx.chance.imbue = false;
    ctx.chance.skill = 2000;
    let cooking = skill == 39;
    let row = RecipeRowV1 {
        id: if cooking { 312 } else { 16 },
        unknown_1: 0,
        skill,
        difficulty,
        salvage_type: 0,
        success_w_c_i_d: if cooking { 8251 } else { 2457 },
        success_amount: 1,
        success_message: None,
        fail_w_c_i_d: if cooking { 8254 } else { 0 },
        fail_amount: u32::from(cooking),
        fail_message: None,
        success_destroy_source_chance: if cooking { 0. } else { 1. },
        success_destroy_source_amount: u32::from(!cooking),
        success_destroy_source_message: None,
        success_destroy_target_chance: 1.,
        success_destroy_target_amount: 1,
        success_destroy_target_message: None,
        fail_destroy_source_chance: if cooking { 0. } else { 1. },
        fail_destroy_source_amount: u32::from(!cooking),
        fail_destroy_source_message: None,
        fail_destroy_target_chance: 1.,
        fail_destroy_target_amount: 1,
        fail_destroy_target_message: None,
        data_id: 0,
        last_modified: String::new(),
    };
    let output = CraftOutput {
        structure: None,
        id: SUCCESS.0,
        template: row.success_w_c_i_d,
        amount: 1,
        maximum: 1,
        unit_value: 15,
        unit_burden: 1,
        stack_key: 20,
        valid_wield: 0,
        attuned: false,
    };
    let failure = cooking.then_some(CraftOutput {
        id: FAILURE.0,
        template: 8254,
        stack_key: 21,
        ..output
    });
    let modifier = RecipeModRowV1 {
        id: 1,
        recipe_id: row.id,
        executes_on_success: true,
        health: cost,
        stamina: 0,
        mana: 0,
        unknown_7: false,
        data_id: 0,
        unknown_9: 0,
        instance_id: 0,
    };
    let rows = NativeRecipeRows {
        mods: &[modifier],
        ..Default::default()
    };
    let prepared = prepare_trade_recipe(&row, 1, rows, Some(output), failure, None).unwrap();
    (ctx, prepared.recipe)
}
fn receipt(ticket: &bace_simulation::CraftingTicket) -> InventoryReceipt {
    InventoryReceipt {
        operation: ticket.operation,
        revisions: ticket
            .inventory
            .changes
            .iter()
            .map(|c| (c.after.id, c.after.revision))
            .collect(),
    }
}
#[test]
fn pumpkin_outcomes_keep_the_knife_and_create_only_the_selected_item() {
    for success in [true, false] {
        let mut k = proficiency_kernel(0);
        let (mut ctx, recipe) = inputs(39, if success { 90 } else { 3000 }, 0);
        if !success {
            ctx.chance.skill = 1;
        }
        k.execute_tinker(action(1), &ctx, &craft_item(2), &craft_item(3), &recipe)
            .unwrap();
        let ticket = k.take_crafting_proposal().unwrap();
        let bace_simulation::CraftingDecision::Tinker(p) = &ticket.decision else {
            panic!()
        };
        assert_eq!(p.success, success);
        assert!(p.valid_outputs());
        assert_eq!(ticket.proficiency.is_some(), success);
        assert!(k.inventory_item(SUCCESS).is_none() && k.inventory_item(FAILURE).is_none());
        k.confirm_crafting_committed(&receipt(&ticket)).unwrap();
        assert!(k.inventory_item(EntityId(2)).is_some());
        assert!(k.inventory_item(EntityId(3)).is_none());
        let (kept, other, template) = if success {
            (SUCCESS, FAILURE, 8251)
        } else {
            (FAILURE, SUCCESS, 8254)
        };
        assert_eq!(k.inventory_item(kept).unwrap().template, template);
        assert!(k.inventory_item(other).is_none());
        assert!(k.confirm_crafting_committed(&receipt(&ticket)).is_err());
    }
}
#[test]
fn alchemy_cost_is_reserved_then_spent_only_with_a_successful_receipt() {
    let mut k = proficiency_kernel(0);
    let health = |k: &Kernel| {
        k.world()
            .vital(EntityId(1), bace_entity::EntityVital::Health)
            .unwrap()
            .current
    };
    for (seq, cost) in [(1, -100), (2, -10), (3, -10)] {
        let (ctx, recipe) = inputs(38, 100, cost);
        let op = k.execute_tinker(action(seq), &ctx, &craft_item(2), &craft_item(3), &recipe);
        assert_eq!(health(&k), 100);
        if seq == 1 {
            assert!(op.is_err());
            assert!(k.take_crafting_proposal().is_none());
            continue;
        }
        let op = op.unwrap();
        let ticket = k.take_crafting_proposal().unwrap();
        assert_eq!(ticket.vital_cost.unwrap().after, 90);
        assert!(k.world().has_reserved_vitals(EntityId(1)));
        if seq == 2 {
            k.reject_crafting(op).unwrap();
        } else {
            k.confirm_crafting_committed(&receipt(&ticket)).unwrap();
        }
        assert!(!k.world().has_reserved_vitals(EntityId(1)));
        assert_eq!(health(&k), if seq == 2 { 100 } else { 90 });
        assert_eq!(k.inventory_item(SUCCESS).is_some(), seq == 3);
    }
}
#[test]
fn only_positive_difficulty_requires_training_and_adds_the_aura() {
    for skill in [38, 39] {
        let (mut ctx, recipe) = inputs(skill, 90, 0);
        ctx.chance.skill = 85;
        ctx.chance.lum_craft = 5;
        ctx.chance.trained = false;
        assert_eq!(recipe.chance(ctx.chance), Err(CraftError::Untrained));
        let (_, easy) = inputs(skill, 0, 0);
        assert_eq!(easy.chance(ctx.chance).unwrap().probability, 1.);
        assert!(!easy.has_difficulty());
        assert_eq!(easy.proficiency, None);
        ctx.chance.trained = true;
        assert_eq!(recipe.chance(ctx.chance).unwrap().probability, 0.5);
    }
}

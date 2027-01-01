//! ACE World v0.9.295, common Fletching result. The random stream is
//! server-owned. Verify inventory admission and transaction boundaries.
use super::*;
const RESULT: EntityId = EntityId(0x80000100);
fn inputs() -> (CraftContext, PreparedRecipe) {
    let mut ctx = context();
    ctx.chance.foolproof = false;
    ctx.chance.imbue = false;
    ctx.chance.tool_workmanship = 0.;
    ctx.chance.target_workmanship = 0.;
    ctx.chance.skill = 2000;
    let mut recipe = recipe();
    recipe.id = 6008;
    recipe.increment_tinker_count = false;
    recipe.proficiency = Some((37, 385));
    recipe.ammunition = vec![AmmunitionStack {
        id: RESULT.0,
        structure: None,
        template: 43951,
        amount: 100,
        maximum: 3000,
        unit_burden: 1,
        unit_value: 100,
        stack_key: 1234,
        valid_wield: 0x800000,
        attuned: false,
    }];
    for branch in [&mut recipe.success, &mut recipe.failure] {
        branch.consume_target = 1;
        branch.destroy_target_chance = 1.;
        branch.mutations.clear();
    }
    (ctx, recipe)
}
#[test]
fn fletching_uses_trained_current_plus_aura_and_quotes_the_exact_stack() {
    let (mut ctx, mut recipe) = inputs();
    let mut k = proficiency_kernel(0);
    ctx.chance.skill = 380;
    ctx.chance.lum_craft = 5;
    ctx.chance.trained = false;
    assert_eq!(recipe.chance(ctx.chance), Err(CraftError::Untrained));
    ctx.chance.trained = true;
    let chance = k
        .quote_tinker(action(1), &ctx, &craft_item(2), &craft_item(3), &recipe, 30)
        .unwrap();
    assert_eq!(
        (
            chance.effective_skill,
            chance.difficulty,
            chance.probability
        ),
        (385, 385, 0.5)
    );
    recipe.ammunition[0].amount = 200;
    assert_eq!(
        k.confirm_tinker(action(2), &ctx, &craft_item(2), &craft_item(3), &recipe),
        Err(CraftError::StaleConfirmation)
    );
    assert!(k.take_crafting_proposal().is_none());
}
#[test]
fn exact_receipt_creates_one_stack_and_rollback_retains_the_ingredients() {
    let (ctx, recipe) = inputs();
    let mut k = proficiency_kernel(0);
    for seq in 1..=2 {
        let op = k
            .execute_tinker(action(seq), &ctx, &craft_item(2), &craft_item(3), &recipe)
            .unwrap();
        let ticket = k.take_crafting_proposal().unwrap();
        assert_eq!(ticket.inventory.actor_burden, 100);
        assert_eq!(ticket.inventory.changes.len(), 3);
        assert!(ticket.proficiency.is_some());
        assert!(k.inventory_item(RESULT).is_none());
        if seq == 1 {
            k.reject_crafting(op).unwrap();
            assert!(k.inventory_item(EntityId(2)).is_some());
            assert!(k.inventory_item(EntityId(3)).is_some());
            continue;
        }
        let receipt = InventoryReceipt {
            operation: op,
            revisions: ticket
                .inventory
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        };
        k.confirm_crafting_committed(&receipt).unwrap();
        assert!(k.confirm_crafting_committed(&receipt).is_err());
        let item = k.inventory_item(RESULT).unwrap();
        assert_eq!((item.stack, item.template, item.revision), (100, 43951, 1));
        assert_eq!(
            item.place,
            ItemPlace::Contained {
                container: EntityId(1),
                slot: 0,
                equipped: 0
            }
        );
        assert!(k.inventory_item(EntityId(2)).is_none());
        assert!(k.inventory_item(EntityId(3)).is_none());
    }
}
#[test]
fn failed_roll_does_not_create_ammo_or_credit_and_overburden_cannot_spend_inputs() {
    let (mut ctx, mut recipe) = inputs();
    let mut k = proficiency_kernel(0);
    recipe.ammunition[0].unit_burden = 500;
    assert!(
        k.execute_tinker(action(1), &ctx, &craft_item(2), &craft_item(3), &recipe)
            .is_err()
    );
    assert!(k.take_crafting_proposal().is_none());
    assert!(k.inventory_item(EntityId(2)).is_some());
    ctx.chance.skill = 1;
    recipe.proficiency = Some((37, 3000));
    let op = k
        .execute_tinker(action(2), &ctx, &craft_item(2), &craft_item(3), &recipe)
        .unwrap();
    let ticket = k.take_crafting_proposal().unwrap();
    assert!(ticket.proficiency.is_none());
    assert_eq!(ticket.inventory.changes.len(), 2);
    assert!(
        ticket
            .inventory
            .changes
            .iter()
            .all(|c| c.after.place == ItemPlace::Removed)
    );
    k.reject_crafting(op).unwrap();
}

#[test]
fn big_barbed_bundle_preserves_quantity_and_maximum_across_four_distinct_slots() {
    let (ctx, mut recipe) = inputs();
    recipe.id = 4470;
    recipe.proficiency = Some((37, 50));
    let mut k = proficiency_kernel(0);
    recipe.ammunition = (0..4)
        .map(|i| AmmunitionStack {
            id: RESULT.0 + i,
            template: 8826,
            amount: 250,
            maximum: 250,
            ..recipe.ammunition[0]
        })
        .collect();
    let op = k
        .execute_tinker(action(1), &ctx, &craft_item(2), &craft_item(3), &recipe)
        .unwrap();
    let ticket = k.take_crafting_proposal().unwrap();
    assert_eq!(ticket.inventory.actor_burden, 1000);
    let receipt = InventoryReceipt {
        operation: op,
        revisions: ticket
            .inventory
            .changes
            .iter()
            .map(|c| (c.after.id, c.after.revision))
            .collect(),
    };
    k.confirm_crafting_committed(&receipt).unwrap();
    for slot in 0..4 {
        let item = k.inventory_item(EntityId(RESULT.0 + slot)).unwrap();
        assert_eq!(
            item.place,
            ItemPlace::Contained {
                container: EntityId(1),
                slot,
                equipped: 0
            }
        );
        assert_eq!(
            (item.template, item.stack, item.maximum_stack),
            (8826, 250, 250)
        );
    }
}

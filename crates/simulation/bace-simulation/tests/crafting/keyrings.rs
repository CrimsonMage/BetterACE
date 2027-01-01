//! ACE-World recipe 4263 adds a Sturdy Iron Key. The last insertion wears
//! out the ring but leaves the stored key available for recipe 4270.
use super::*;

fn int(id: u32) -> PropertyKey {
    PropertyKey {
        kind: PropertyKind::Int,
        id,
    }
}

#[test]
fn final_keyring_insertion_waits_for_receipt_and_keeps_the_worn_ring() {
    let mut k = kernel();
    let mut ring = item(4, 2);
    ring.structure = Some(1);
    ring.template = 23194;
    k.register_inventory_item(ring).unwrap();
    let mut key = item(5, 3);
    key.structure = Some(1);
    key.template = 6876;
    k.register_inventory_item(key).unwrap();
    let mut source = craft_item(4);
    source.properties.insert(int(92), PropertyValue::Int(1));
    let mut target = craft_item(5);
    target.properties.insert(int(92), PropertyValue::Int(1));
    let mut context = context();
    context.chance.imbue = false;
    context.chance.foolproof = false;
    context.chance.trained = false;
    let mut recipe = recipe();
    recipe.keyring = Some(KeyringAction::Insert);
    recipe.id = 4263;
    recipe.increment_tinker_count = false;
    recipe.failure.mutations.clear();
    recipe.success = RecipeBranch {
        consume_source: 0,
        consume_target: 1,
        destroy_source_chance: 0.,
        destroy_target_chance: 1.,
        mutations: [(92, -1), (193, 1)]
            .map(|(id, change)| Mutation {
                participant: Participant::Source,
                key: int(id),
                kind: MutationKind::Add(PropertyValue::Int(change)),
            })
            .into(),
    };
    recipe.requirements = [
        (92, RequirementComparison::Greater, 0),
        (193, RequirementComparison::Less, 24),
    ]
    .map(|(id, comparison, value)| Requirement {
        participant: Participant::Source,
        key: int(id),
        comparison,
        value: PropertyValue::Int(value),
        absent_is_default: true,
    })
    .into();
    let op = k
        .execute_tinker(action(1), &context, &source, &target, &recipe)
        .unwrap();
    let ticket = k.take_crafting_proposal().unwrap();
    assert_eq!(k.inventory_item(EntityId(4)).unwrap().structure, Some(1));
    assert!(k.inventory_item(EntityId(5)).is_some());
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
    assert_eq!(k.inventory_item(EntityId(4)).unwrap().structure, Some(0));
    assert!(k.inventory_item(EntityId(5)).is_none());
    assert!(k.confirm_crafting_committed(&receipt).is_err());
}

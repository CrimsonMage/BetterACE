//! Prepared fresh factory state for inventory splits. Runs outside simulation;
//! callers pass an immutable accepted content generation and a reserved identity.
use crate::game_inventory::FrozenInventoryItem;
use bace_content::WeenieV1;
use bace_inventory::{InventoryItem, ItemPlace};
use bace_storage_codec::EntitySaveV1;
use bace_types::EntityId;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug)]
pub struct PreparedStack {
    pub item: InventoryItem,
    pub frozen: FrozenInventoryItem,
}

pub fn prepare_split_stack(
    template: &WeenieV1,
    template_revision: u64,
    id: EntityId,
    amount: u32,
    destination: ItemPlace,
    wield_requirements_met: bool,
) -> Result<PreparedStack, String> {
    prepare_instance_split(
        template,
        template,
        template_revision,
        id,
        amount,
        destination,
        wield_requirements_met,
    )
}

/// Use fresh factory defaults, except for binding qualities belonging to the
/// source instance. This includes player gifts of part of a stack.
pub(crate) fn prepare_instance_split(
    template: &WeenieV1,
    source: &WeenieV1,
    template_revision: u64,
    id: EntityId,
    amount: u32,
    destination: ItemPlace,
    wield_requirements_met: bool,
) -> Result<PreparedStack, String> {
    if source.weenie_id != template.weenie_id || !bace_loot::is_stackable(template.weenie_type) {
        return Err("non-stackable split template".into());
    }
    prepare_new_item(
        template,
        source,
        template_revision,
        id,
        amount,
        destination,
        wield_requirements_met,
    )
}

/// Ordinary carried recipe products only. Additional owners are required
/// for side-pack items, nested contents, generators and restricted items.
pub(crate) fn plain_craft_result(template: &WeenieV1) -> bool {
    matches!(template.weenie_type, 1 | 4 | 18 | 32 | 38 | 44 | 51)
        && template.properties.create_list.is_empty()
        && template.properties.generators.is_empty()
        && !template
            .properties
            .bools
            .iter()
            .any(|p| matches!(p.id, 51 | 81) && p.value)
        && template
            .properties
            .ints
            .iter()
            .all(|p| p.id != 279 || p.value == 0)
}

/// Creating a new product is independent of player split eligibility.
pub(crate) fn prepare_craft_output(
    template: &WeenieV1,
    revision: u64,
    id: EntityId,
    amount: u32,
    destination: ItemPlace,
) -> Result<PreparedStack, String> {
    if !(template.weenie_type == 5
        || template.weenie_type == 22 && amount == 1
        || plain_craft_result(template))
    {
        return Err("unsupported crafting result".into());
    }
    prepare_new_item(template, template, revision, id, amount, destination, false)
}

fn prepare_new_item(
    template: &WeenieV1,
    source: &WeenieV1,
    template_revision: u64,
    id: EntityId,
    amount: u32,
    destination: ItemPlace,
    wield_requirements_met: bool,
) -> Result<PreparedStack, String> {
    if !(0x80000000..=0xfffffffe).contains(&id.0)
        || template_revision == 0
        || destination == ItemPlace::Removed
    {
        return Err("invalid fresh split identity/template/destination".into());
    }
    let int = |id| {
        template
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.value)
    };
    let positive = |id, default| {
        u32::try_from(int(id).unwrap_or(default))
            .map_err(|_| "negative split template property".to_string())
    };
    let maximum_stack = positive(11, 1)?;
    if amount == 0 || amount > maximum_stack {
        return Err("invalid fresh split quantity".into());
    }
    let template_stack = positive(12, 1)?.max(1);
    let unit_burden = positive(13, int(5).unwrap_or(0) / template_stack as i32)?;
    let unit_value = positive(15, int(19).unwrap_or(0) / template_stack as i32)?;
    let unique = match int(279).unwrap_or(0) {
        0 => false,
        1 => true,
        _ => return Err("split unique count requires explicit inventory limit".into()),
    };
    let mut state = template.clone();
    // Int33 (Bonded) and Int114 (Attuned) are part of both the frozen item
    // and its merge identity. Do not replace sticky or destroy-on-death
    // instance values with those from a newer accepted template.
    // Splitting or gifting part of an existing stack cannot start a new
    // lifespan. Neither a new template nor a different owner can rebind it.
    for id in [33, 114, 98, 267] {
        let observed = source
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.value);
        if int(id) != observed {
            if let Some(value) = observed {
                crate::game_inventory::set(&mut state.properties.ints, id, value);
            } else {
                state.properties.ints.retain(|p| p.id != id);
            }
        }
    }
    state.properties.ints.retain(|p| p.id != 268);
    for id in [17, 31, 38] {
        copy_optional(
            &mut state.properties.instance_ids,
            &source.properties.instance_ids,
            id,
        );
    }
    copy_optional(
        &mut state.properties.strings,
        &source.properties.strings,
        25,
    );
    state
        .properties
        .instance_ids
        .retain(|p| ![1, 2, 3, 6].contains(&p.id));
    state.properties.positions.retain(|p| p.id != 1);
    state.properties.ints.retain(|p| ![10, 53].contains(&p.id));
    let mut identity = state.clone();
    identity.class_name = "stack_identity".into();
    identity.last_modified = None;
    identity.properties.authoring_metadata = None;
    identity
        .properties
        .ints
        .retain(|p| ![5, 12, 19, 98, 268].contains(&p.id));
    let bytes = bace_content_tools::compile_template(&identity).map_err(|e| e.to_string())?;
    let hash = Sha256::digest(bytes);
    let item = InventoryItem {
        structure: crate::game_inventory::structure(template)?,
        id,
        revision: 0,
        template: template.weenie_id,
        stack_key: u64::from_le_bytes(hash[..8].try_into().map_err(|_| "stack hash")?),
        place: destination,
        stack: amount,
        maximum_stack,
        unit_burden,
        unit_value,
        pack_slot: false,
        is_container: false,
        attuned: state
            .properties
            .ints
            .iter()
            .any(|p| p.id == 114 && p.value != 0),
        trade_reserved: false,
        active_pet: false,
        unique,
        quest_allowed: true,
        valid_wield: positive(9, 0)?,
        incompatible_wield: 0,
        wield_requirements_met,
    };
    for (property, value) in [
        (12, u64::from(amount)),
        (5, u64::from(amount) * u64::from(unit_burden)),
        (19, u64::from(amount) * u64::from(unit_value)),
    ] {
        crate::game_inventory::set(
            &mut state.properties.ints,
            property,
            i32::try_from(value).map_err(|_| "split value overflow")?,
        );
    }
    Ok(PreparedStack {
        item,
        frozen: FrozenInventoryItem {
            corpse: None,
            construction: None,
            source_destination: None,
            enchantments: Vec::new(),
            entity: EntitySaveV1 {
                object_id: id.0,
                template_revision,
                mutation_revision: 0,
                state,
            },
            // Absence here means no prior durable row. The proposal always
            // supplies an explicit final world/container/equipment location.
            placement: None,
            persisted_version: 0,
        },
    })
}

fn copy_optional<T: Clone>(
    to: &mut Vec<bace_content::Property<T>>,
    from: &[bace_content::Property<T>],
    id: u32,
) {
    if let Some(row) = from.iter().find(|p| p.id == id) {
        crate::game_inventory::set(to, id, row.value.clone());
    } else {
        to.retain(|p| p.id != id);
    }
}

/// A merge keeps the target row. It must not extend a lifetime, erase
/// crafting credit or rebind the source to a different character.
pub(crate) fn same_stack_bindings(a: &WeenieV1, b: &WeenieV1) -> bool {
    fn value<T>(rows: &[bace_content::Property<T>], id: u32) -> Option<&T> {
        rows.iter().find(|p| p.id == id).map(|p| &p.value)
    }
    let bindings = |state: &WeenieV1| {
        let int = |id| value(&state.properties.ints, id).copied().unwrap_or(0);
        let lifetime = value(&state.properties.ints, 267).map(|seconds| (*seconds, int(98)));
        let identities = [17, 31, 38].map(|id| {
            value(&state.properties.instance_ids, id)
                .copied()
                .unwrap_or(0)
        });
        (state.weenie_id, int(33), int(114), lifetime, identities)
    };
    bindings(a) == bindings(b)
        && value(&a.properties.strings, 25) == value(&b.properties.strings, 25)
}

/// Recheck both exact rows before the durable write. The simulation's
/// coarse attuned flag cannot distinguish Sticky, and neither flag captures
/// a changed death policy. A same-template check alone is insufficient.
pub(crate) fn check_stack_bindings(
    items: &[FrozenInventoryItem],
    source: EntityId,
    target: EntityId,
) -> Result<(), String> {
    let state = |item: EntityId| {
        items
            .iter()
            .find(|row| row.entity.object_id == item.0)
            .map(|row| &row.entity.state)
            .ok_or("stack binding baseline missing")
    };
    if !same_stack_bindings(state(source)?, state(target)?) {
        return Err("inventory stack binding mismatch".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;

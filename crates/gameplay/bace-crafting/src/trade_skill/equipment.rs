//! Owned, unequipped equipment upgrades. ACE 47edade3 Player_Use verifies
//! TargetType. RecipeManager.GetRecipeChance gives unskilled non-tinkers a
//! guaranteed success. ModifyItem updates the existing object, even when a
//! copy-to-target modifier has a SuccessResult index and no result was made.
use super::TradeRecipe;
use crate::{
    CraftError, Mutation, MutationKind, NativeRecipe, NativeRecipeRows, Participant, PropertyKind,
    PropertyValue, prepare_native_recipe,
};
use bace_content::{RecipeRowV1, WeenieV1};

pub fn prepare_equipment_recipe(
    row: &RecipeRowV1,
    revision: u64,
    rows: NativeRecipeRows<'_>,
    tool: &WeenieV1,
    target: &WeenieV1,
) -> Result<NativeRecipe, CraftError> {
    // Splitting or merging a modified stack needs a recomputed stack key.
    // Restrict in-place upgrades to single equipment items.
    let int = |item: &WeenieV1, id| {
        item.properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.value)
    };
    if !matches!(tool.weenie_type, 38 | 44)
        || !matches!(target.weenie_type, 1..=4 | 6 | 35 | 38)
        || int(tool, 94).unwrap_or(0) & int(target, 1).unwrap_or(0) == 0
        || int(target, 11).unwrap_or(1) != 1
        || int(target, 12).unwrap_or(1) != 1
    {
        return Err(CraftError::Unsupported);
    }
    // Eternal Ivory and Eternal Leather intentionally retain the original
    // source. All other reviewed tools expend exactly one unit.
    let reusable = matches!((tool.weenie_id, row.id), (30092, 9069) | (30093, 9070));
    let debit = u32::from(!reusable);
    if row.skill != 0
        || row.difficulty != 0
        || row.salvage_type != 0
        || row.data_id != 0
        || row.success_w_c_i_d != 0
        || row.fail_w_c_i_d != 0
        || row.success_destroy_source_amount != debit
        || row.success_destroy_source_chance != f64::from(debit)
        || row.success_destroy_target_amount != 0
        || row.success_destroy_target_chance != 0.
        || rows
            .mods
            .iter()
            .any(|m| m.instance_id != 0 || m.unknown_7 || !m.executes_on_success)
    {
        return Err(CraftError::Unsupported);
    }
    // Compile through the same native requirement, script and modification
    // rules as the other recipes, including the result-to-target fallback.
    let mut native = prepare_native_recipe(row, revision, rows)?;
    if native.recipe.success.mutations.is_empty()
        || !native.recipe.success.mutations.iter().all(reviewed_change)
    {
        return Err(CraftError::Unsupported);
    }
    native.recipe.trade = Some(TradeRecipe {
        cost: None,
        skill: 0,
        difficulty: 0,
        success: None,
        failure: None,
        craftsman: None,
        restricted_to: None,
    });
    Ok(native)
}

// Keep scripts and property families which would require other aggregate
// owners out of the generic path. In particular a target mutation cannot
// generate currency, change ownership, or write the actor's properties.
fn reviewed_change(mutation: &Mutation) -> bool {
    use MutationKind as M;
    use PropertyKind as K;
    use PropertyValue as V;
    mutation.participant == Participant::Target
        && matches!(
            (mutation.key.kind, mutation.key.id, &mutation.kind),
            // Retain, unretain, Lucky White Rabbit's Foot.
            (K::Int, 171, M::Script(0x38000043 | 0x3800004e | 0x39000001))
                | (K::Bool, 99, M::Set(V::Bool(false)))
                | (K::Bool, 130, M::Set(V::Bool(_)))
                | (K::Int, 114, M::Set(V::Int(0)))
                | (K::Int, 166, M::Set(V::Int(_)))
                | (K::Int, 44, M::Add(V::Int(_)))
                | (K::Int, 311, M::SetBitsOn(_))
                | (K::DataId, 50, M::Set(V::DataId(_)))
                | (K::Float, 138, M::Set(V::Float(_)))
                | (
                    K::Float,
                    15 | 16 | 18 | 29 | 63 | 149 | 150,
                    M::Add(V::Float(_))
                )
                | (
                    K::String,
                    25 | 39,
                    M::Copy {
                        participant: Participant::Actor,
                        ..
                    }
                )
                | (K::InstanceId, 38, M::CopyIdentity(Participant::Actor))
        )
}

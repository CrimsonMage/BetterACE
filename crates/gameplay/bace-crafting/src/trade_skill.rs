//! ACE 47edade3 RecipeManager.HasDifficulty, GetRecipeChance, CreateDestroyItems,
//! CreateItem, ModifyString and ModifyInstanceIDRuleSet. Both candidate results are bound before the
//! quote. Only the rolled branch is ever passed to inventory and persistence.
use crate::{
    ChanceInput, CraftContext, CraftError, CraftOutput, NativeRecipe, NativeRecipeRows,
    PreparedRecipe, PropertyKey, PropertyKind, PropertyValue, TinkerChance,
};
use bace_content::{RecipeRowV1, WeenieV1};
mod equipment;
pub use equipment::prepare_equipment_recipe;

#[derive(Clone, Debug, PartialEq)]
pub struct TradeRecipe {
    cost: Option<AlchemyCost>,
    skill: u32,
    difficulty: u32,
    success: Option<CraftOutput>,
    failure: Option<CraftOutput>,
    craftsman: Option<String>,
    restricted_to: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlchemyCost {
    Health(u32),
    Mana(u32),
}

impl TradeRecipe {
    pub fn cost(&self) -> Option<AlchemyCost> {
        self.cost
    }

    pub fn selected(&self, success: bool) -> &[CraftOutput] {
        if success {
            self.success.as_slice()
        } else {
            self.failure.as_slice()
        }
    }

    pub(crate) fn check_actor(&self, context: &CraftContext) -> Result<(), CraftError> {
        if self.restricted_to.is_some_and(|id| id != context.actor) {
            return Err(CraftError::StaleConfirmation);
        }
        if let Some(name) = &self.craftsman {
            let string = |id| {
                context.properties.get(&PropertyKey {
                    kind: PropertyKind::String,
                    id,
                })
            };
            if !matches!(string(25).or_else(||string(1)), Some(PropertyValue::String(current)) if current==name)
            {
                return Err(CraftError::StaleConfirmation);
            }
        }
        Ok(())
    }

    pub(crate) fn chance(
        &self,
        recipe: &PreparedRecipe,
        input: ChanceInput,
    ) -> Result<TinkerChance, CraftError> {
        let difficulty = self.skill > 0 && self.difficulty > 0;
        if !recipe.ammunition.is_empty()
            || recipe.keyring.is_some()
            || recipe.increment_tinker_count
            || input.imbue
            || input.foolproof
            || recipe.proficiency != difficulty.then_some((self.skill, self.difficulty))
        {
            return Err(CraftError::InvalidState);
        }
        if !difficulty {
            return Ok(TinkerChance {
                difficulty: 0,
                effective_skill: 0,
                probability: 1.0,
            });
        }
        crate::ammunition::skill_check(input, self.difficulty)
    }
}

/// ACE only overrides the template's stack when the requested amount exceeds one.
pub fn crafted_quantity(template: &WeenieV1, amount: u32) -> Result<u32, CraftError> {
    if amount > 1 {
        return Ok(amount);
    }
    u32::try_from(
        template
            .properties
            .ints
            .iter()
            .find(|p| p.id == 12)
            .map_or(1, |p| p.value),
    )
    .ok()
    .filter(|n| *n > 0)
    .ok_or(CraftError::InvalidState)
}

/// Prepare result-only properties before the adapter derives the stack key.
/// ACE ModifyString copies the player's CraftsmanName or Name onto the result.
pub fn craft_result_template(
    row: &RecipeRowV1,
    rows: &NativeRecipeRows<'_>,
    success: bool,
    actor_id: u32,
    actor: &WeenieV1,
    result: &mut WeenieV1,
) -> Result<Option<String>, CraftError> {
    let template = if success {
        row.success_w_c_i_d
    } else {
        row.fail_w_c_i_d
    };
    if template == 0 || result.weenie_id != template {
        return Err(CraftError::InvalidState);
    }
    // ACE ModifyInstanceIDRuleSet uses the authenticated player GUID,
    // independent of the recipe's Source value on CopyFromSourceToResult.
    for entry in rows
        .iid_mods
        .iter()
        .filter(|m| m.index == if success { 3 } else { 7 } && m.r#enum == 4)
    {
        if !matches!(entry.stat, 31 | 38) || matches!(actor_id, 0 | u32::MAX) {
            return Err(CraftError::Unsupported);
        }
        let id = entry.stat as u32;
        let fields = &mut result.properties.instance_ids;
        if let Some(field) = fields.iter_mut().find(|p| p.id == id) {
            field.value = actor_id;
        } else {
            fields.push(bace_content::Property {
                id,
                value: actor_id,
            });
            fields.sort_by_key(|field| field.id);
        }
    }
    if !rows
        .string_mods
        .iter()
        .any(|m| m.index == if success { 3 } else { 7 } && m.r#enum == 4 && m.stat == 25)
    {
        return Ok(None);
    }
    let name = |id| {
        actor
            .properties
            .strings
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.value.as_str())
    };
    let value = name(25)
        .or_else(|| name(1))
        .filter(|s| !s.is_empty() && s.len() <= 4096)
        .ok_or(CraftError::InvalidState)?
        .to_owned();
    let strings = &mut result.properties.strings;
    match strings.binary_search_by_key(&25, |p| p.id) {
        Ok(index) => strings[index].value = value.clone(),
        Err(index) => strings.insert(
            index,
            bace_content::Property {
                id: 25,
                value: value.clone(),
            },
        ),
    }
    Ok(Some(value))
}

pub fn prepare_trade_recipe(
    row: &RecipeRowV1,
    revision: u64,
    rows: NativeRecipeRows<'_>,
    success: Option<CraftOutput>,
    failure: Option<CraftOutput>,
    craftsman: Option<String>,
) -> Result<NativeRecipe, CraftError> {
    prepare_trade_recipe_for_actor(row, revision, rows, success, failure, craftsman, None)
}

/// A result with AllowedActivator or AllowedWielder binds the quote to the
/// same actor that supplied the fresh item's instance properties.
pub fn prepare_trade_recipe_for_actor(
    row: &RecipeRowV1,
    revision: u64,
    rows: NativeRecipeRows<'_>,
    success: Option<CraftOutput>,
    failure: Option<CraftOutput>,
    craftsman: Option<String>,
    actor: Option<u32>,
) -> Result<NativeRecipe, CraftError> {
    let mut restricted_to = None;
    for field in rows.iid_mods.iter().filter(|entry| entry.r#enum == 4) {
        let parent = rows
            .mods
            .iter()
            .find(|p| p.id == field.recipe_mod_id)
            .ok_or(CraftError::InvalidState)?;
        if !matches!(field.stat, 31 | 38)
            || field.index != if parent.executes_on_success { 3 } else { 7 }
        {
            return Err(CraftError::Unsupported);
        }
        if (if parent.executes_on_success {
            success
        } else {
            failure
        })
        .is_some()
        {
            let owner = actor
                .filter(|id| !matches!(*id, 0 | u32::MAX))
                .ok_or(CraftError::InvalidState)?;
            restricted_to = Some(owner);
        }
    }
    if !matches!(row.skill, 0 | 37..=39) || row.salvage_type != 0 || row.data_id != 0 {
        return Err(CraftError::Unsupported);
    }
    // Extra safety for unskilled combinations. Cooking explicitly includes
    // reusable Infinite Dried Rations (6198, 6199) with no ingredient debit.
    if row.skill == 0
        && (success.is_some()
            && !(row.success_destroy_source_chance == 1. && row.success_destroy_source_amount > 0
                || row.success_destroy_target_chance == 1.
                    && row.success_destroy_target_amount > 0)
            || failure.is_some()
                && !(row.fail_destroy_source_chance == 1. && row.fail_destroy_source_amount > 0
                    || row.fail_destroy_target_chance == 1. && row.fail_destroy_target_amount > 0))
    {
        return Err(CraftError::Unsupported);
    }
    for (template, amount, item) in [
        (row.success_w_c_i_d, row.success_amount, success),
        (row.fail_w_c_i_d, row.fail_amount, failure),
    ] {
        if let Some(item) = item {
            if item.structure.is_some()
                || template == 0
                || template != item.template
                || !(0x80000000..=0xfffffffe).contains(&item.id)
                || item.amount == 0
                || item.amount > item.maximum
                || (amount > 1 && amount != item.amount)
            {
                return Err(CraftError::InvalidState);
            }
        } else if template != 0 {
            return Err(CraftError::InvalidState);
        }
    }
    if matches!((success,failure),(Some(a),Some(b)) if a.id==b.id) {
        return Err(CraftError::Duplicate);
    }
    let mut named = false;
    for row in rows.string_mods.iter().filter(|m| m.r#enum == 4) {
        let parent = rows
            .mods
            .iter()
            .find(|p| p.id == row.recipe_mod_id)
            .ok_or(CraftError::InvalidState)?;
        if row.stat != 25 || row.index != if parent.executes_on_success { 3 } else { 7 } {
            return Err(CraftError::Unsupported);
        }
        // Rows 291–293 have a mirrored mod on the no-output failure.
        named |= (if parent.executes_on_success {
            success
        } else {
            failure
        })
        .is_some();
    }
    if named != craftsman.is_some()
        || craftsman
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 4096)
    {
        return Err(CraftError::InvalidState);
    }
    let mut cost = None;
    for m in rows
        .mods
        .iter()
        .filter(|m| (m.health, m.stamina, m.mana) != (0, 0, 0))
    {
        if cost.is_some() || row.skill != 38 || row.difficulty == 0 || !m.executes_on_success {
            return Err(CraftError::Unsupported);
        }
        cost = Some(match (m.health, m.stamina, m.mana) {
            (h, 0, 0) if h < 0 => AlchemyCost::Health(h.unsigned_abs()),
            (0, 0, m) if m < 0 => AlchemyCost::Mana(m.unsigned_abs()),
            _ => return Err(CraftError::Unsupported),
        });
    }
    let trade = TradeRecipe {
        cost,
        skill: row.skill,
        difficulty: row.difficulty,
        success,
        failure,
        craftsman,
        restricted_to,
    };
    crate::native_recipe::prepare(row, revision, rows, vec![], Some(trade))
}

impl PreparedRecipe {
    pub fn is_tinkering(&self) -> bool {
        self.trade.is_none() && self.keyring.is_none() && self.ammunition.is_empty()
    }
    pub fn has_difficulty(&self) -> bool {
        self.is_tinkering() || self.proficiency.is_some()
    }
}

impl crate::CraftProposal {
    pub fn valid_outputs(&self) -> bool {
        match &self.trade {
            Some(trade) => self.outputs == trade.selected(self.success),
            None => self.outputs.is_empty() || self.success && self.outputs.len() <= 4,
        }
    }
}

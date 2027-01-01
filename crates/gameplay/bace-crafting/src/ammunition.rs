//! ACE RecipeManager.GetRecipeChance, CreateDestroyItems and CreateItem.
//! The cold adapter binds one reserved object to the actual result template.
//! This data is part of the quoted recipe and never comes from the client.
use crate::{ChanceInput, CraftError, PreparedRecipe, TinkerChance};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CraftOutput {
    pub structure: Option<u32>,
    pub id: u32,
    pub template: u32,
    pub amount: u32,
    pub maximum: u32,
    pub unit_value: u32,
    pub unit_burden: u32,
    pub stack_key: u64,
    pub valid_wield: u32,
    pub attuned: bool,
}

impl PreparedRecipe {
    pub fn chance(&self, input: ChanceInput) -> Result<TinkerChance, CraftError> {
        if let Some(trade) = &self.trade {
            return trade.chance(self, input);
        }
        if self.keyring.is_some() {
            self.validate_keyring()?;
            return Ok(TinkerChance {
                difficulty: 0,
                effective_skill: 0,
                probability: 1.0,
            });
        }
        let Some(stack) = self.ammunition.first() else {
            return crate::tinker_chance(input);
        };
        let Some((37, difficulty)) = self.proficiency else {
            return Err(CraftError::InvalidState);
        };
        if self.ammunition.len() > 4
            || self.ammunition.iter().enumerate().any(|(index, other)| {
                !(0x80000000..=0xfffffffe).contains(&other.id)
                    || other.amount == 0
                    || other.amount > stack.maximum
                    || self.ammunition[..index]
                        .iter()
                        .any(|prev| prev.id == other.id)
                    || *other
                        != (CraftOutput {
                            id: other.id,
                            amount: other.amount,
                            ..*stack
                        })
            })
            || stack.template == 0
            || stack.structure.is_some()
            || !(stack.valid_wield == 0x800000
                || stack.template == 44371 && stack.valid_wield == 0x400000)
            || difficulty == 0
            || input.imbue
            || input.foolproof
            || self.increment_tinker_count
            || !self.success.mutations.is_empty()
            || !self.failure.mutations.is_empty()
        {
            return Err(CraftError::InvalidState);
        }
        skill_check(input, difficulty)
    }
}
pub(crate) fn skill_check(input: ChanceInput, difficulty: u32) -> Result<TinkerChance, CraftError> {
    if !input.trained {
        return Err(CraftError::Untrained);
    }
    let difficulty = i32::try_from(difficulty).map_err(|_| CraftError::Overflow)?;
    let effective_skill = i32::try_from(
        input
            .skill
            .checked_add(input.lum_craft)
            .ok_or(CraftError::Overflow)?,
    )
    .map_err(|_| CraftError::Overflow)?;
    let probability = crate::chance::skill_chance(effective_skill, difficulty)?;
    Ok(TinkerChance {
        difficulty,
        effective_skill,
        probability,
    })
}

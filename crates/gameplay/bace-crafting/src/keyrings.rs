//! ACE RecipeManager.GetRecipeChance and ModifyItem. The two directions
//! use different participants. Taking a key back never repairs the ring.
use crate::{
    CraftError, CraftOutput, MutationKind, NativeRecipe, NativeRecipeRows, Participant,
    PreparedRecipe, PropertyValue, RequirementComparison as Compare,
};
use bace_content::RecipeRowV1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyringAction {
    Insert,
    Extract,
}

pub fn prepare_keyring_recipe(
    row: &RecipeRowV1,
    revision: u64,
    rows: NativeRecipeRows<'_>,
    output: Option<CraftOutput>,
) -> Result<NativeRecipe, CraftError> {
    if row.skill != 0
        || row.difficulty != 0
        || row.salvage_type != 0
        || row.fail_amount != 0
        || row.success_amount != u32::from(output.is_some())
        || row.success_w_c_i_d != output.map_or(0, |item| item.template)
    {
        return Err(CraftError::Unsupported);
    }
    let mut native =
        crate::native_recipe::prepare(row, revision, rows, output.into_iter().collect(), None)?;
    native.recipe.keyring = Some(if output.is_some() {
        KeyringAction::Extract
    } else {
        KeyringAction::Insert
    });
    native.recipe.validate_keyring()?;
    Ok(native)
}

impl PreparedRecipe {
    pub(crate) fn validate_keyring(&self) -> Result<(), CraftError> {
        let Some(action) = self.keyring else {
            return Ok(());
        };
        let branch = &self.success;
        let add = |participant, id, delta| {
            branch.mutations.iter().any(|m| {
                m.participant == participant
                    && m.key.id == id
                    && m.kind == MutationKind::Add(PropertyValue::Int(delta))
            })
        };
        let requires = |participant, id, comparison, value| {
            self.requirements.iter().any(|r| {
                r.participant == participant
                    && r.key.id == id
                    && r.comparison == comparison
                    && r.value == PropertyValue::Int(value)
            })
        };
        use Participant::{Source, Target};
        let valid = match action {
            KeyringAction::Insert => {
                self.ammunition.is_empty()
                    && branch.consume_target == 1
                    && branch.destroy_target_chance == 1.0
                    && self.requirements.len() == 2
                    && requires(Source, 193, Compare::Less, 24)
                    && requires(Source, 92, Compare::Greater, 0)
                    && branch.mutations.len() == 2
                    && add(Source, 92, -1)
                    && add(Source, 193, 1)
            }
            KeyringAction::Extract => {
                matches!(self.ammunition.as_slice(),[key] if key.template>0 && (0x80000000..=0xfffffffe).contains(&key.id)
                && key.valid_wield==0 && key.amount==1 && key.maximum==1 && key.structure==Some(1))
                    && branch.consume_target == 0
                    && self.requirements.len() == 1
                    && requires(Target, 193, Compare::Greater, 0)
                    && branch.mutations.len() == 1
                    && add(Target, 193, -1)
            }
        };
        if !valid
            || branch.consume_source != 0
            || self.increment_tinker_count
            || self.proficiency.is_some()
            || !self.failure.mutations.is_empty()
        {
            return Err(CraftError::Unsupported);
        }
        Ok(())
    }
}

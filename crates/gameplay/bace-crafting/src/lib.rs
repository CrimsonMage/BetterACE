//! Recipes, salvage and crafting mutations.
//!
//! See ARCHITECTURE.md for dependency and implementation contracts.
mod trade_skill;
pub use trade_skill::{
    AlchemyCost, TradeRecipe, craft_result_template, crafted_quantity, prepare_equipment_recipe,
    prepare_trade_recipe, prepare_trade_recipe_for_actor,
};
mod ammunition;
pub use ammunition::{CraftOutput, CraftOutput as AmmunitionStack};
mod keyrings;
pub use keyrings::{KeyringAction, prepare_keyring_recipe};
mod chance;
mod recipe;
mod salvage;
mod script_table;
mod scripts;
mod types;
pub use scripts::{apply_recipe_script, recipe_script_supported};

pub use chance::{ChanceInput, TinkerChance, material_modifier, tinker_chance};
pub use recipe::{
    Confirmation, CraftContext, CraftItem, CraftPropertyUpdate, CraftProposal, PreparedRecipe,
    RecipeBranch, propose_craft, quote_craft, roll_tinker,
};
pub use salvage::{
    SalvageBag, SalvageInput, SalvageProposal, SalvageRequest, SalvageResult, SalvageSkills,
    SalvageTool, UnsupportedSalvage, propose_salvage, salvage_amount,
};
pub use types::{
    CraftError, Mutation, MutationKind, Participant, PropertyKey, PropertyKind, PropertyValue,
    Requirement, RequirementComparison,
};

mod native_recipe;
pub use native_recipe::{
    NativeRecipe, NativeRecipeRows, prepare_ammunition_recipe, prepare_native_recipe,
};

mod confirmation;
pub use confirmation::propose_confirmed_craft;

mod tinker_selection;
pub use tinker_selection::{
    is_foolproof_tinker, select_equipment_recipe, select_new_tinkering_recipe,
};

mod messages;
pub use messages::{tinker_confirmation_text, tinker_result_text};

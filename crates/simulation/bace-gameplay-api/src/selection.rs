//! Source ephemeral query/appraisal state; authority remains with simulation.
use crate::ActionContext;
use bace_types::EntityId;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TargetSelection {
    pub health: Option<EntityId>,
    pub mana: Option<EntityId>,
    pub requested_appraisal: Option<EntityId>,
    pub current_appraisal: Option<EntityId>,
    /// Fence repeat assessments against a reused client-visible identifier.
    /// Non-combatants have no combat GUID. A static belongs to an activation,
    /// and an item in a pack has no independent world position.
    pub requested_object: Option<AppraisedObject>,
    pub requested_body: Option<bace_types::ObjectGuid>,
    pub current_body: Option<bace_types::ObjectGuid>,
    pub appraisal_requested_at: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppraisedObject {
    Static {
        block: u16,
        epoch: u64,
        revision: u64,
    },
    Carried {
        owner: crate::CharacterBinding,
        template: u32,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetQueryKind {
    Health,
    ItemMana,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedItemManaQuery {
    pub revision: u64,
    pub current: Option<i32>,
    pub maximum: Option<i32>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TargetQueryResponse {
    Health {
        target: EntityId,
        fraction: f32,
    },
    ItemMana {
        target: EntityId,
        fraction: f32,
        success: u32,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetQueryEvent {
    pub context: ActionContext,
    pub response: Option<TargetQueryResponse>,
}

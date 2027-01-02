//! Trusted immutable inventory inputs and correlated single-owner decisions.
pub mod exchange;
use crate::{InventoryReceipt, InventoryTicket, PreparedStackDrop};
use bace_gameplay_api::{
    ActionContext, CharacterBinding, GeneratorLocation, InventoryRejection, InventoryRequest,
};
use bace_inventory::{InventoryAuthority, StackSplitPreparation};
use bace_magic::EnchantmentEntry;
use bace_types::EntityId;
use std::collections::BTreeMap;

pub struct InventoryPreparedRequest {
    pub context: ActionContext,
    pub request: InventoryRequest,
    /// World-owner evidence; never populate these flags directly from wire data.
    pub authority: InventoryAuthority,
    pub split: Option<StackSplitPreparation>,
    pub drop: Option<Box<PreparedStackDrop>>,
}
pub struct InventoryCommand {
    pub correlation: u64,
    pub kind: InventoryCommandKind,
}
pub enum InventoryCommandKind {
    /// From the runtime's accepted placement only. No wire action constructs this.
    ExpireGround {
        root: EntityId,
        revision: u64,
        due_millis: u64,
        unix_millis: u64,
    },
    /// Trusted timer derived from the saved item at this exact revision.
    /// Server-only and independent of client action sequences.
    ExpireItem {
        binding: CharacterBinding,
        item: EntityId,
        revision: u64,
        lifespan: bace_inventory::lifespan::Lifespan,
        unix_millis: u64,
    },
    WriteItem {
        binding: CharacterBinding,
        sequence: u32,
        item: EntityId,
        revision: u64,
    },
    Exchange(Box<exchange::ExchangeCommand>),
    Propose(Box<InventoryPreparedRequest>),
    /// Live contained-only ingress; ancestry and unequipped state are rechecked by the owner.
    ProposeOwned(Box<InventoryPreparedRequest>),
    InspectLive {
        context: ActionContext,
        request: InventoryRequest,
    },
    ProposeLive(Box<InventoryLivePrepared>),
    ProposeEquipment(Box<crate::PreparedEquipmentRequest>),
    /// Server-only. Retire the spent stack and all equipment effects in one receipt.
    DequipExpired {
        request: Box<crate::PreparedEquipmentRequest>,
        revision: u64,
        lifespan: bace_inventory::lifespan::Lifespan,
        unix_millis: u64,
    },
    ProposeGroundEquipment(
        Box<crate::PreparedEquipmentRequest>,
        Box<InventoryInspection>,
    ),
    PrepareEquipmentPhysical {
        operation: u64,
        prepared: Box<crate::PreparedEquipmentPhysical>,
    },
    Commit(InventoryReceipt),
    Reject {
        operation: u64,
    },
}
#[derive(Clone, Debug)]
pub struct ItemSpeechChange {
    pub item: EntityId,
    pub program: bace_emotes::ItemSpeech,
    pub registry: Option<(
        crate::NpcAggregateFence,
        crate::ItemExperienceRegistryChange,
    )>,
}

#[derive(Clone, Debug)]
pub struct InventoryOperation {
    pub speech: Option<std::sync::Arc<ItemSpeechChange>>,
    /// Adopt with the world placement receipt, never at movement admission.
    pub item_scripts: Vec<(EntityId, bace_emotes::ItemQuestProgram)>,
    pub item_quests: Option<(crate::NpcAggregateFence, Vec<bace_quests::QuestChange>)>,
    pub storage_fence: Option<crate::HouseContainerView>,
    pub corpse_decay: Vec<crate::CorpseDecayChange>,
    pub equipment: Option<std::sync::Arc<crate::EquipmentEffectsPatch>>,
    pub equipment_vitals: Option<crate::EquipmentVitalChange>,
    pub equipment_health_update: bool,
    /// ACE selectable-slot combat-mode change, adopted with the equipment receipt.
    pub equipment_mode_after: Option<u32>,
    pub request: InventoryRequest,
    pub binding: CharacterBinding,
    pub actor_revision: u64,
    pub ticket: InventoryTicket,
    pub transient: Vec<EntityId>,
    /// Accepted before-poses and preflighted after-poses, keyed by item identity.
    pub positions: BTreeMap<EntityId, GeneratorLocation>,
    pub world_placement: Option<crate::StackWorldPlacement>,
    pub enchantments: BTreeMap<EntityId, Vec<EnchantmentEntry>>,
}
#[derive(Clone, Debug)]
pub enum InventoryDecision {
    Expiring(Box<InventoryTicket>),
    Writing(Box<InventoryTicket>),
    Exchange(Box<exchange::ExchangeDecision>),
    Proposed(Box<InventoryOperation>),
    Inspected(Box<InventoryInspection>),
    /// Motion completed. No ownership, action sequence or inventory slot has been consumed.
    GroundWieldReady(Box<InventoryInspection>),
    EquipmentPrepared(Box<InventoryOperation>),
    MotionStarted,
    Motion(InventoryMotion),
    Committed(InventoryTicket),
    /// Only a new receipt can carry an accepted equipment ForceMotion.
    CommittedWithMotion(InventoryTicket, InventoryMotion),
    Rejected {
        operation: u64,
    },
}
#[derive(Clone, Debug)]
pub struct InventoryOutcome {
    pub correlation: u64,
    pub result: Result<InventoryDecision, InventoryRejection>,
}
impl InventoryCommand {
    pub fn valid_bounds(&self) -> bool {
        self.correlation != 0
            && match &self.kind {
                InventoryCommandKind::Exchange(c) => c.bounded(),
                InventoryCommandKind::ExpireGround { root, revision, due_millis, unix_millis } =>
                    (0x8000_0000..=0xffff_fffe).contains(&root.0) && *revision != 0 && due_millis <= unix_millis,
                InventoryCommandKind::ExpireItem {
                    binding, item, revision, ..
                } | InventoryCommandKind::WriteItem {
                    binding,
                    item,
                    revision,
                    ..
                } => binding.actor.0 != 0 && item.0 != 0 && *revision != 0,
                InventoryCommandKind::Propose(p) | InventoryCommandKind::ProposeOwned(p) => {
                    p.context.actor.0 != 0
                        && p.context.actor == p.authority.actor
                        && p.split.as_ref().is_none_or(|s| {
                            s.fresh.id.0 != 0
                                && s.fresh.stack > 0
                                && s.fresh.stack <= s.fresh.maximum_stack
                        })
                }
                InventoryCommandKind::InspectLive { context, .. } => context.actor.0 != 0,
                InventoryCommandKind::ProposeLive(p) => {
                    p.evidence.context.actor.0 != 0
                        && p.speech.as_ref().is_none_or(|(program,_)|program.say.len()<=1024 && !matches!(&program.continuation,Some(bace_emotes::ItemContinuation::Direct(text)) if text.len()>1024))
                        && p.evidence.rows.len() <= 1024
                        && p.request.context == p.evidence.context
                        && p.request.request == p.evidence.request
                        && p.motions.len() <= 5
                        && p.use_radius.is_finite()
                        && (0.0..=100.0).contains(&p.use_radius)
                        && (!p.constructed_acquisition
                            || matches!(p.evidence.request, InventoryRequest::Move { .. }))
                }
                InventoryCommandKind::ProposeGroundEquipment(_, proof) if proof.rows.len() != 1 => false,
                InventoryCommandKind::DequipExpired { request, revision, .. }
                    if *revision == 0 || request.request.context.sequence != 0
                        || !matches!(request.request.request, InventoryRequest::Move {..}) => false,
                InventoryCommandKind::DequipExpired{request:p,..}
                | InventoryCommandKind::ProposeEquipment(p) | InventoryCommandKind::ProposeGroundEquipment(p, _) => {
                    p.request.context.actor.0 != 0
                        && p.effects.items.len() <= 128
                        && p.slots.len() <= 65
                        && p.stance.as_ref().is_none_or(|chain| {
                            chain.motion == 0x8000_003c
                                && chain.speed == 1.
                                && chain.source_transition().is_some_and(|transition| {
                                    transition.after.style == 0x8000_003c
                                        && !transition.continues_cycle
                                })
                        })
                        && p.request.split.as_ref().is_none_or(|split| {
                            matches!(p.request.request, InventoryRequest::SplitToWield { .. })
                                && p.request.authority.new_item == Some(split.fresh.id)
                                && split.fresh.id.0 != 0
                                && split.fresh.stack > 0
                                && split.fresh.stack <= split.fresh.maximum_stack
                        })
                        && p.request.drop.is_none()
                }
                InventoryCommandKind::PrepareEquipmentPhysical {
                    operation,
                    prepared,
                } => {
                    *operation != 0
                        && prepared.motions.len() <= 128
                        && prepared.locomotion_styles.len() <= 4
                        && prepared.death_motions.len() <= 16
                        && prepared.source.equipment.len() <= 64
                        && prepared.source.qualities.len() <= 32768
                }
                InventoryCommandKind::Commit(receipt) => {
                    receipt.operation != 0
                        && !receipt.revisions.is_empty()
                        && receipt.revisions.len() <= 1024
                }
                InventoryCommandKind::Reject { operation } => *operation != 0,
            }
    }
}

#[derive(Clone, Debug)]
pub struct InventoryInspection {
    /// Only simulation can attest the completed pickup and original use radius.
    pub(crate) pickup: Option<(u64, f32)>,
    pub house_view: Option<crate::HouseContainerView>,
    pub context: ActionContext,
    pub request: InventoryRequest,
    pub epoch: u16,
    pub motion: Option<bace_motion::SourceMotionState>,
    pub target: Option<EntityId>,
    pub target_corpse: bool,
    pub rows: Vec<bace_inventory::InventoryItem>,
}
pub struct InventoryLivePrepared {
    pub speech: Option<(
        bace_emotes::ItemSpeech,
        Option<crate::PreparedGeneratorEnchantment>,
    )>,
    /// Derived from the immutable instance before approach.
    pub item_quests: Option<bace_emotes::ItemQuestProgram>,
    pub evidence: InventoryInspection,
    pub request: InventoryPreparedRequest,
    /// Cold-verified construction companion for each Creature/Cow in the
    /// inspected source tree. Simulation still checks the exact live owner.
    pub constructed_acquisition: bool,
    pub motions: BTreeMap<u32, std::sync::Arc<bace_motion::PreparedMotionChain>>,
    pub drop_shape: Option<std::sync::Arc<bace_physics::CollisionShape>>,
    pub use_radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InventoryMotion {
    pub actor: EntityId,
    pub style: u32,
    pub command: Option<u32>,
}

impl InventoryOperation {
    /// Equipment swaps remove old effects before installing the new item.
    /// Reordering an already-equipped item must not refresh a quest.
    pub fn equipment_triggers(
        &self,
    ) -> impl Iterator<Item = (EntityId, u32, bace_emotes::ItemTrigger)> + '_ {
        use bace_emotes::ItemTrigger;
        use bace_inventory::ItemPlace;
        [ItemTrigger::Unwield, ItemTrigger::Wield]
            .into_iter()
            .flat_map(move |trigger| {
                self.ticket
                    .proposal
                    .changes
                    .iter()
                    .filter_map(move |change| {
                        let was = match change.before.as_ref().map(|b| b.place) {
                            Some(ItemPlace::Contained { equipped, .. }) => equipped != 0,
                            Some(ItemPlace::World) | None => false,
                            Some(ItemPlace::Removed) => return None,
                        };
                        let equipped = match change.after.place {
                            ItemPlace::Contained { equipped, .. } => equipped,
                            // ACE RemoveItemForGive unwields before the NPC consumes it.
                            ItemPlace::Removed => 0,
                            ItemPlace::World => return None,
                        };
                        (was != (equipped != 0) && was == (trigger == ItemTrigger::Unwield))
                            .then_some((change.after.id, change.after.template, trigger))
                    })
            })
    }
}

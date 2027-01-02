//! Source-prepared healer use held through one item/player durable receipt.
use bace_entity::{EntityVital, VitalMutation};
use bace_gameplay_api::{ActionContext, CharacterBinding};
mod scroll;
use bace_inventory::ActivationRequirements;
use bace_types::EntityId;
pub use scroll::PreparedScroll;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::{InventoryReceipt, InventoryTicket};
use bace_motion::{MotionToken, PreparedMotionChain};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct PreparedConsumable {
    pub sound: u32,
    pub scroll: Option<Arc<PreparedScroll>>,
    pub spell: Option<Arc<crate::PreparedMagicDefinition>>,
}

#[derive(Clone, Debug)]
pub struct PreparedHealingKit {
    /// None only for a spell-only food or potion.
    pub vital: Option<EntityVital>,
    pub consumable: Option<PreparedConsumable>,
    pub boost_value: i32,
    pub healkit_mod: f32,
    pub unlimited_use: bool,
    pub max_structure: Option<u32>,
    pub template_value: Option<u32>,
    pub activation: Option<ActivationRequirements>,
}

impl PreparedHealingKit {
    pub fn motion_for(&self, other: bool) -> u32 {
        if other && self.consumable.is_none() {
            0x1000_010f
        } else {
            self.motion()
        }
    }
    pub fn motion(&self) -> u32 {
        match &self.consumable {
            None => 0x1000_010e,
            Some(food) if food.scroll.is_some() => 0x4000_001c,
            Some(food) if food.sound == 0x40 => 0x4000_001a,
            Some(_) => 0x4000_001b,
        }
    }
}

/// Authored lockpick modifiers and resistance from the visible target.
#[derive(Clone, Copy, Debug)]
pub struct PreparedLockpick {
    pub additive: i32,
    pub multiplier: f64,
    pub resistance: Option<i32>,
}

/// Key or lockpick properties prepared from the accepted owned item and its cached
/// template. The live Structure and Value still come from inventory.
#[derive(Clone, Debug)]
pub struct PreparedKey {
    pub pick: Option<PreparedLockpick>,
    pub code: Option<String>,
    pub opens_any_lock: bool,
    pub unlimited_use: bool,
    pub max_structure: Option<u32>,
    pub template_value: Option<i32>,
    pub template_max_structure: Option<u32>,
    pub activation: Option<ActivationRequirements>,
}

/// Authored Gem.ActOnUse signal and optional immediate activation broadcast.
#[derive(Clone, Debug)]
pub struct PreparedSignalGem {
    pub template: u32,
    pub activation: ActivationRequirements,
    pub seconds: f64,
    pub signal: String,
    pub announcement: Option<String>,
}

/// Gem.UseGem adds a contract directly. Activation-only tablets additionally
/// stamp a quest before deleting the item.
#[derive(Clone, Debug)]
pub struct PreparedItemContract {
    pub template: u32,
    pub contract: u32,
    pub quest: Option<String>,
    pub group: u16,
    pub seconds: f64,
}

#[derive(Clone, Debug)]
pub struct ItemContractChange {
    pub source: EntityId,
    pub profile: PreparedItemContract,
    pub membership: bace_quests::ContractChange,
    pub stamp: Option<bace_quests::QuestChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemRewardKind {
    ToolEmote,
    GemEmote,
    UseCreateItem,
}

#[derive(Clone, Debug)]
pub enum HealingKitCommand {
    ActivateContract {
        correlation: u64,
        context: ActionContext,
        item: EntityId,
        item_revision: u64,
        profile: Box<PreparedItemContract>,
    },
    /// A complete Give and consumption program selected on the cold owner.
    Redeem {
        correlation: u64,
        context: ActionContext,
        item: EntityId,
        item_revision: u64,
        template: u32,
        reward: Box<bace_inventory::InventoryItem>,
        kind: ItemRewardKind,
    },
    CraftToolSound {
        correlation: u64,
        context: ActionContext,
        item: EntityId,
        item_revision: u64,
        template: u32,
        sound: u32,
    },
    SignalGem {
        correlation: u64,
        context: ActionContext,
        item: EntityId,
        item_revision: u64,
        event: [u8; 16],
        profile: Box<PreparedSignalGem>,
    },
    /// Give one item for a pet's authored owner buff using one durable receipt.
    FeedPet {
        correlation: u64,
        context: ActionContext,
        item: EntityId,
        item_revision: u64,
        pet: EntityId,
        amount: u32,
    },
    PollPetGive {
        correlation: u64,
        context: ActionContext,
        pet: EntityId,
        cancel: bool,
    },
    UseKey {
        correlation: u64,
        context: ActionContext,
        item: EntityId,
        item_revision: u64,
        target: EntityId,
        profile: Box<PreparedKey>,
    },
    Use {
        correlation: u64,
        context: ActionContext,
        item: EntityId,
        item_revision: u64,
        target: EntityId,
        patient: Option<CharacterBinding>,
        profile: Box<PreparedHealingKit>,
        motion: Arc<PreparedMotionChain>,
    },
    Commit {
        correlation: u64,
        operation: u64,
        receipt: Option<InventoryReceipt>,
    },
    Reject {
        correlation: u64,
        operation: u64,
    },
}
impl HealingKitCommand {
    pub fn valid_bounds(&self) -> bool {
        match self {
            Self::ActivateContract {
                correlation,
                context,
                item,
                item_revision,
                profile,
            } => {
                *correlation != 0
                    && context.actor.0 != 0
                    && item.0 != 0
                    && *item_revision != 0
                    && profile.template != 0
                    && profile.contract != 0
                    && (1..0x8000).contains(&profile.group)
                    && (0.0..=86400.).contains(&profile.seconds)
                    && profile.seconds > 0.
                    && profile
                        .quest
                        .as_deref()
                        .is_none_or(|key| bace_quests::quest_key(key).is_ok())
            }
            Self::Redeem {
                correlation,
                context,
                item,
                item_revision,
                template,
                reward,
                kind,
            } => {
                *correlation != 0
                    && context.actor.0 != 0
                    && item.0 != 0
                    && *item_revision != 0
                    && *template != 0
                    && reward.id != *item
                    && (0x80000000..=0xffff_fffe).contains(&reward.id.0)
                    && reward.template != 0
                    && reward.revision == 1
                    && (1..=reward.maximum_stack).contains(&reward.stack)
                    && (reward.stack == 1 || *kind == ItemRewardKind::UseCreateItem)
                    && !reward.is_container
            }
            Self::CraftToolSound {
                correlation,
                context,
                item,
                item_revision,
                template,
                sound,
            } => {
                *correlation != 0
                    && context.actor.0 != 0
                    && item.0 != 0
                    && *item_revision != 0
                    && *template != 0
                    && (1..=0xcc).contains(sound)
            }
            Self::SignalGem {
                correlation,
                context,
                item,
                item_revision,
                event,
                profile,
            } => {
                *correlation != 0
                    && context.actor.0 != 0
                    && item.0 != 0
                    && *item_revision != 0
                    && *event != [0; 16]
                    && profile.template != 0
                    && profile
                        .activation
                        .cooldown
                        .is_some_and(|g| (1..0x8000).contains(&g))
                    && profile.seconds.is_finite()
                    && profile.seconds > 0.
                    && profile.seconds <= 86400.
                    && profile.signal.len() <= 4096
                    && !profile.signal.trim().is_empty()
                    && !profile.signal.contains('\0')
                    && profile
                        .announcement
                        .as_ref()
                        .is_none_or(|t| t.len() <= 4096 && !t.is_empty() && !t.contains('\0'))
            }
            Self::PollPetGive {
                correlation,
                context,
                pet,
                ..
            } => *correlation != 0 && context.actor.0 != 0 && pet.0 != 0,
            Self::FeedPet {
                correlation,
                context,
                item,
                item_revision,
                pet,
                amount,
            } => {
                *correlation != 0
                    && context.actor.0 != 0
                    && item.0 != 0
                    && *item_revision != 0
                    && pet.0 != 0
                    && *amount > 0
            }
            Self::UseKey {
                correlation,
                context,
                item,
                item_revision,
                target,
                profile,
            } => {
                *correlation != 0
                    && context.actor.0 != 0
                    && item.0 != 0
                    && *item_revision != 0
                    && target.0 != 0
                    && profile.code.as_ref().is_none_or(|code| code.len() <= 1024)
            }
            Self::Use {
                correlation,
                context,
                item,
                item_revision,
                target,
                patient,
                profile,
                motion,
            } => {
                *correlation != 0
                    && context.actor.0 != 0
                    && item.0 != 0
                    && *item_revision != 0
                    && target.0 != 0
                    && profile.healkit_mod.is_finite()
                    && (0.0..=1000.0).contains(&profile.healkit_mod)
                    && profile.max_structure.is_none_or(|n| n <= u16::MAX as u32)
                    && (if context.actor == *target {
                        patient.is_none()
                    } else {
                        profile.consumable.is_none() && patient.is_some_and(|p| p.actor == *target)
                    })
                    && motion.motion == profile.motion_for(*target != context.actor)
                    && motion.speed == 1.0
            }
            Self::Commit {
                correlation,
                operation,
                receipt,
            } => {
                *correlation != 0
                    && *operation != 0
                    && receipt
                        .as_ref()
                        .is_none_or(|r| r.operation == *operation && r.revisions.len() <= 1024)
            }
            Self::Reject {
                correlation,
                operation,
            } => *correlation != 0 && *operation != 0,
        }
    }
    pub fn correlation(&self) -> u64 {
        match self {
            Self::Use { correlation, .. }
            | Self::UseKey { correlation, .. }
            | Self::ActivateContract { correlation, .. }
            | Self::Redeem { correlation, .. }
            | Self::CraftToolSound { correlation, .. }
            | Self::SignalGem { correlation, .. }
            | Self::FeedPet { correlation, .. }
            | Self::PollPetGive { correlation, .. }
            | Self::Commit { correlation, .. }
            | Self::Reject { correlation, .. } => *correlation,
        }
    }
}

#[derive(Clone, Debug)]
pub struct HealingKitTicket {
    pub operation: u64,
    pub context: ActionContext,
    pub target: EntityId,
    pub patient: Option<(CharacterBinding, u64)>,
    pub learned_spell: Option<u16>,
    pub contract: Option<Box<ItemContractChange>>,
    pub unlock: Option<EntityId>,
    pub inventory: Option<InventoryTicket>,
    pub actor_revision: u64,
    pub vitals: Vec<VitalMutation>,
    pub spell_change: Option<Arc<crate::ItemExperienceRegistryChange>>,
    pub proficiency: Option<crate::CraftingProficiency>,
    pub success: bool,
    pub critical: bool,
    pub heal_amount: u32,
    pub stamina_cost: u32,
}

#[derive(Clone, Debug)]
pub enum HealingKitDecision {
    CraftToolSound {
        item: EntityId,
        sound: u32,
    },
    Signaled {
        recipients: usize,
        announcement: Option<String>,
    },
    Approaching,
    MotionStarted {
        actor: EntityId,
        style: u32,
        command: u32,
    },
    Proposed(HealingKitTicket),
    Committed(HealingKitTicket),
    Rejected(u64),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealingKitError {
    Cowers,
    Cooldown,
    ContractListFull(u32),
    RewardBurden,
    RewardPackFull,
    RewardContainerSlotsFull,
    Key(bace_interactions::KeyUseError),
    Ownership,
    UnsupportedTarget,
    DifferentPk,
    AlreadyKnown,
    SchoolUntrained,
    SchoolTooLow,
    NotTrained,
    FullVital,
    Busy,
    RecentPk,
    Stale,
    Capacity,
    Content,
    Receipt,
    MotionDisrupted,
    Airborne,
}
#[derive(Clone, Debug)]
pub struct HealingKitOutcome {
    pub correlation: u64,
    pub context: Option<ActionContext>,
    pub result: Result<HealingKitDecision, HealingKitError>,
}
pub(crate) struct HealingKits {
    pub pending: BTreeMap<u64, HealingKitTicket>,
    pub animations: BTreeMap<EntityId, HealingAnimation>,
    pub returns: BTreeMap<EntityId, MotionToken>,
    pub completed_returns: BTreeSet<EntityId>,
    pub outcomes: VecDeque<HealingKitOutcome>,
    pub capacity: usize,
}
impl HealingKits {
    pub fn new(capacity: usize) -> Self {
        Self {
            pending: BTreeMap::new(),
            animations: BTreeMap::new(),
            returns: BTreeMap::new(),
            completed_returns: BTreeSet::new(),
            outcomes: VecDeque::new(),
            capacity: capacity.min(4096),
        }
    }
}

pub(crate) struct HealingAnimation {
    pub correlation: u64,
    pub context: ActionContext,
    pub item: EntityId,
    pub item_revision: u64,
    pub target: EntityId,
    pub profile: PreparedHealingKit,
    pub token: MotionToken,
    pub read_until: Option<u64>,
    pub patient: Option<CharacterBinding>,
    pub approach: Option<(
        crate::kernel::world_use::WorldApproach,
        Arc<PreparedMotionChain>,
    )>,
    pub missing_vital: Option<u32>,
    pub start_cell: bace_types::CellId,
    pub start_position: bace_geometry::Vec3,
}

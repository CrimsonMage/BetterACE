//! Bounded live housing work transferred to the simulation owner.
use crate::{HousingPaymentBinding, HousingReceipt, HousingRegistration, HousingTicket};
use bace_gameplay_api::{ActionContext, HousingRejection, HousingRequest};

pub struct HousingCommand {
    pub correlation: u64,
    pub action: HousingAction,
}

#[derive(Clone)]
pub struct HousingEntry {
    pub context: ActionContext,
    pub registration: HousingRegistration,
    pub source_revision: u64,
    pub interaction: HousingInteraction,
    pub account_age: u64,
    pub previous_purchase: i64,
    pub owns_house: bool,
    pub now: i64,
}

#[derive(Clone)]
pub enum HousingInteraction {
    GiveDeed {
        recipient: bace_types::EntityId,
        deed: bace_housing::PaymentItem,
    },
    HiddenHook {
        hook: crate::HouseContainer,
        item: bace_types::EntityId,
        revision: u64,
        source: std::sync::Arc<bace_content::WeenieV1>,
        requirements: std::sync::Arc<bace_inventory::ActivationRequirements>,
        mansion: bool,
        spells: std::sync::Arc<[crate::PreparedMagicDefinition]>,
    },
    Boot {
        guest: Option<bace_types::EntityId>,
        home: bace_interactions::PortalPosition,
        destination: Option<bace_interactions::PortalPosition>,
    },
    Container(crate::HouseContainer, bool),
    Profile,
    Query,
    AllegianceQuery,
    OwnerAllegianceQuery,
    Change(HousingRequest, Vec<bace_housing::PaymentItem>),
    Due {
        enabled: bool,
    },
}

impl HousingInteraction {
    /// Bound the source before cloning or compiling its emote program.
    pub fn hook_emotes_bounded(source: &bace_content::WeenieV1) -> bool {
        let sets = &source.properties.emotes;
        sets.len() <= 128
            && sets.iter().all(|set| set.actions.len() <= 64)
            && sets.iter().map(|set| set.actions.len()).sum::<usize>() <= 512
    }
}

/// Authored link positions for removing visitors after a permission receipt.
#[derive(Clone, Copy)]
pub struct HousingBootSite {
    pub issuer: ActionContext,
    pub home: bace_interactions::PortalPosition,
    pub destination: Option<bace_interactions::PortalPosition>,
}

#[derive(Clone)]
pub enum HousingAction {
    ResolveAllegiance(ActionContext),
    /// Server-only notification after a durable eviction of an offline owner.
    Evict {
        house: bace_types::EntityId,
        generation: u64,
    },
    Enter(Box<HousingEntry>),
    PollDeed {
        context: ActionContext,
        recipient: bace_types::EntityId,
        cancel: bool,
    },
    Prepare {
        operation: u64,
        grants: Vec<bace_inventory::InventoryItem>,
    },
    Confirm {
        boot: Option<HousingBootSite>,
        actor_revision: u64,
        household: HousingReceipt,
        inventory: Option<(HousingPaymentBinding, crate::InventoryReceipt)>,
    },
    Reject {
        operation: u64,
        inventory: Option<HousingPaymentBinding>,
    },
}

pub enum HousingDecision {
    AllegianceMonarch(bace_types::EntityId),
    ApproachingDeed,
    AccessEnforcementFailed(HousingRejection),
    HiddenCastRejected {
        spell: u32,
        stage: &'static str,
        cause: bace_gameplay_api::CastRejection,
    },
    HiddenHook {
        /// Books redirect to their own reading protocol without an emote.
        index: Option<usize>,
        /// Actor stance for an authored ForceMotion, separate from proxy motion.
        target_style: Option<u32>,
        /// Internal magic owner receipt. Cleared before runtime publication.
        cast: Option<(bace_types::EntityId, u32)>,
        /// A repeatable cosmetic timer advanced the player's quest revision.
        quest_stamped: bool,
    },
    Boot {
        submitted: u32,
        busy: u32,
        offline: bool,
    },
    Container(bool),
    Read,
    Reserved(Box<HousingTicket>, u64),
    Prepared(Box<(HousingPaymentBinding, crate::InventoryTicket)>),
    Finished,
}

pub struct HousingCommandOutcome {
    pub correlation: u64,
    pub result: Result<HousingDecision, HousingRejection>,
}

impl HousingCommand {
    pub fn valid_bounds(&self) -> bool {
        self.correlation != 0
            && match &self.action {
                HousingAction::ResolveAllegiance(context) => context.actor.0 != 0,
                HousingAction::Evict { house, generation } => {
                    house.0 != 0 && (1..=i64::MAX as u64).contains(generation)
                }
                HousingAction::PollDeed {
                    context, recipient, ..
                } => context.actor.0 != 0 && recipient.0 != 0,
                HousingAction::Enter(entry) => {
                    entry.context.actor.0 != 0
                        && entry.source_revision != 0
                        && entry.registration.state.house.0 != 0
                        && entry.registration.state.rent.len() <= 256
                        && entry.registration.state.guests.len() <= 4096
                        && entry.registration.rules.buy.len() <= 256
                        && match &entry.interaction {
                            HousingInteraction::HiddenHook {
                                item,
                                revision,
                                source,
                                spells,
                                ..
                            } => {
                                item.0 >= 0x8000_0000
                                    && *revision != 0
                                    && HousingInteraction::hook_emotes_bounded(source)
                                    && spells.len() <= 8
                            }
                            HousingInteraction::GiveDeed { recipient, deed } => {
                                recipient.0 != 0
                                    && deed.item.0 != 0
                                    && deed.template == 9549
                                    && deed.count == 1
                                    && deed.revision != 0
                            }
                            HousingInteraction::Change(request, payments) => {
                                payments.len() <= 128
                                    && match request {
                                        HousingRequest::Buy { payments, .. }
                                        | HousingRequest::Rent { payments, .. } => {
                                            payments.len() <= 128
                                        }
                                        HousingRequest::Abandon => payments.len() <= 1,
                                        HousingRequest::Query => false,
                                        _ => payments.is_empty(),
                                    }
                            }
                            _ => true,
                        }
                }
                HousingAction::Prepare { operation, grants } => {
                    *operation != 0
                        && grants.len() <= 64
                        && grants.iter().all(|item| item.id.0 >= 0x8000_0000)
                }
                HousingAction::Confirm {
                    household,
                    inventory,
                    ..
                } => {
                    household.operation != 0
                        && inventory.as_ref().is_none_or(|(binding, receipt)| {
                            binding.housing().operation == household.operation
                                && binding.housing().proposal.payments.len() <= 128
                                && receipt.revisions.len() <= 1024
                        })
                }
                HousingAction::Reject {
                    operation,
                    inventory,
                } => {
                    *operation != 0
                        && inventory.as_ref().is_none_or(|binding| {
                            binding.housing().operation == *operation
                                && binding.housing().proposal.payments.len() <= 128
                        })
                }
            }
    }
}

pub(super) fn grant_template_valid(
    house: &HousingTicket,
    grants: &[bace_inventory::InventoryItem],
) -> bool {
    let mut deed = 0;
    let mut change = 0;
    for item in grants {
        match item.template {
            9549 if item.stack == 1 && !item.is_container => deed += 1,
            273 if item.unit_value == 1 && !item.is_container => {
                change += u64::from(item.stack);
            }
            _ => return false,
        }
    }
    deed == u32::from(house.proposal.reason == bace_housing::HousingReason::Purchase)
        && change == house.proposal.currency_change
}

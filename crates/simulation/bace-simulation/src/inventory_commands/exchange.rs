//! Typed requests between the entered-session adapter and the simulation owner.
//! Initiator and peer bindings come from authenticated player sessions.
use crate::{InventoryReceipt, InventoryTicket};
use bace_gameplay_api::CharacterBinding;
use bace_inventory::InventoryItem;
use bace_types::EntityId;

#[derive(Clone, Debug)]
pub struct ExchangeCommand {
    pub parties: [CharacterBinding; 2],
    pub sequence: u32,
    pub action: ExchangeAction,
}

#[derive(Clone, Debug)]
pub enum ExchangeAction {
    Give {
        item: EntityId,
        amount: u32,
        fresh: Option<InventoryItem>,
    },
    Open,
    Add(EntityId),
    /// The adapter could not prepare this AddToTrade for a private preview.
    /// Invalidate the pair's consent without authorizing an offer.
    RefuseAdd,
    Accept,
    Decline,
    Reset,
    Close,
    Check,
    Commit(InventoryReceipt),
    Reject(u64),
}

impl ExchangeCommand {
    pub(crate) fn bounded(&self) -> bool {
        self.parties[0].actor != self.parties[1].actor
            && self.parties.iter().all(|b| b.actor.0 != 0)
            && match &self.action {
                ExchangeAction::Commit(r) => {
                    r.operation != 0 && (1..=1024).contains(&r.revisions.len())
                }
                ExchangeAction::Reject(operation) => *operation != 0,
                _ => true,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExchangeNotice {
    Opened,
    Added(EntityId),
    Accepted,
    /// Mutual trade failed. Identify whose inventory or activity blocked it.
    Busy(EntityId),
    Overburdened(EntityId),
    NoSlots(EntityId),
    Olthoi(EntityId),
    EnteredCombat,
    Declined,
    Reset,
    Closed,
    Unchanged,
    Refused(u32),
    Committed,
    RolledBack,
}

#[derive(Clone, Debug)]
pub enum ExchangeDecision {
    Notice(ExchangeNotice),
    Pending {
        ticket: InventoryTicket,
        /// Exact (item, former actor) pairs in offer order. A bag is
        /// immediately followed by its descendants, parent before child.
        /// Unrelated slot shifts are carried only by the ticket.
        transfers: Vec<(EntityId, EntityId)>,
        burden: [u64; 2],
    },
}

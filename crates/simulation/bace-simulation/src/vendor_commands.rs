//! Bounded adapter requests for one simulation-owned Shop stock transition.
use crate::{
    GeneratorServiceError, PreparedVendorLazyStock, VendorBuyError, VendorBuyReceipt,
    VendorBuyReservation, VendorBuySource, VendorLazyStockReceipt, VendorLazyStockTicket,
};
use bace_economy::VendorBuyRequest;
use bace_gameplay_api::ActionContext;
use bace_inventory::InventoryItem;
use bace_types::EntityId;

pub struct VendorCommand {
    pub correlation: u64,
    pub action: VendorAction,
}

#[derive(Clone, Copy, Debug)]
pub struct VendorSaleItem {
    pub item: EntityId,
    pub revision: u64,
    pub stack: u32,
    pub unit_value: u32,
}

#[derive(Clone)]
pub struct ResidentVendorOrder {
    pub service: Option<std::sync::Arc<crate::PreparedMagicDefinition>>,
    pub currency: u32,
    /// Validated sale rows and the exact Pyreal payout. Buy requests use stock IDs.
    pub sale: Option<(Vec<VendorSaleItem>, u32)>,
}

pub enum VendorAction {
    OpenResident {
        context: ActionContext,
        vendor: EntityId,
        batch: Option<Box<PreparedVendorLazyStock>>,
        marker: EntityId,
        currency: Option<u32>,
    },
    Reserve {
        context: ActionContext,
        batch: Box<PreparedVendorLazyStock>,
    },
    Adopt {
        context: ActionContext,
        batch: Box<PreparedVendorLazyStock>,
        receipt: VendorLazyStockReceipt,
    },
    Confirm(VendorLazyStockReceipt),
    ReserveDefaultBuy {
        context: ActionContext,
        vendor: EntityId,
        source: VendorBuySource,
        requests: Vec<VendorBuyRequest>,
        prepared: Vec<InventoryItem>,
        operation_id: String,
    },
    ReserveResidentTrade {
        context: ActionContext,
        vendor: EntityId,
        source: VendorBuySource,
        requests: Vec<VendorBuyRequest>,
        prepared: Vec<InventoryItem>,
        operation_id: String,
        trade: ResidentVendorOrder,
    },
    RejectBuy(Box<VendorBuyReservation>),
    ConfirmBuy {
        ticket: Box<VendorBuyReservation>,
        receipt: VendorBuyReceipt,
    },
}

impl VendorCommand {
    pub fn valid_bounds(&self) -> bool {
        self.correlation != 0
            && match &self.action {
                VendorAction::OpenResident {
                    context,
                    vendor,
                    batch,
                    marker,
                    currency,
                } => {
                    context.actor.0 != 0
                        && vendor.0 != 0
                        && *vendor != context.actor
                        && marker.0 != 0
                        && *currency != Some(0)
                        && batch.as_ref().is_none_or(|batch| {
                            batch.vendor == *vendor
                                && batch.marker == *marker
                                && batch.entries.len() <= 1024
                                && batch
                                    .entries
                                    .iter()
                                    .try_fold(0usize, |total, entry| {
                                        total.checked_add(entry.tree.items.len() + 1)
                                    })
                                    .is_some_and(|total| total <= 1024)
                        })
                }
                VendorAction::Reserve { context, batch }
                | VendorAction::Adopt { context, batch, .. } => {
                    context.actor.0 != 0
                        && batch.vendor != context.actor
                        && batch.entries.len() <= 1024
                        && batch
                            .entries
                            .iter()
                            .try_fold(0_usize, |total, entry| {
                                entry
                                    .tree
                                    .items
                                    .len()
                                    .checked_add(1)
                                    .and_then(|count| total.checked_add(count))
                            })
                            .is_some_and(|total| total <= 1024)
                        && batch.operation_id.len() <= 128
                        && !matches!(&self.action, VendorAction::Adopt { receipt, .. } if receipt.items.len() > 1024)
                }
                VendorAction::Confirm(receipt) => receipt.items.len() <= 1024,
                VendorAction::ReserveDefaultBuy {
                    context,
                    vendor,
                    source,
                    requests,
                    prepared,
                    operation_id,
                }
                | VendorAction::ReserveResidentTrade {
                    context,
                    vendor,
                    source,
                    requests,
                    prepared,
                    operation_id,
                    ..
                } => {
                    context.actor.0 != 0
                        && vendor.0 != 0
                        && *vendor != context.actor
                        && source.vendor_expected_version > 0
                        && source.revision != 0
                        && source.hash != [0; 32]
                        && !requests.is_empty()
                        && requests.len() <= 1024
                        && (!prepared.is_empty()
                            || matches!(&self.action,VendorAction::ReserveResidentTrade{trade,..} if trade.service.is_some() && trade.sale.is_none() && requests.len()==1))
                        && prepared.len() <= 1024
                        && !operation_id.is_empty()
                        && operation_id.len() <= 128
                        && operation_id.bytes().all(|byte| byte.is_ascii_graphic())
                        && !matches!(&self.action, VendorAction::ReserveResidentTrade { trade, .. }
                            if trade.currency == 0 || trade.sale.as_ref().is_some_and(|(rows, payout)| rows.is_empty() || rows.len() > 1024 || *payout == 0))
                }
                VendorAction::RejectBuy(ticket) => buy_ticket_bounds(ticket),
                VendorAction::ConfirmBuy { ticket, receipt } => {
                    buy_ticket_bounds(ticket)
                        && receipt.operation_id == ticket.operation_id
                        && receipt.inventory.revisions.len() <= 1024
                }
            }
    }
}

fn buy_ticket_bounds(ticket: &VendorBuyReservation) -> bool {
    ticket.vendor.0 != 0
        && ticket.marker.0 != 0
        && ticket.inventory.operation != 0
        && ticket.inventory.proposal.changes.len() <= 1024
        && !ticket.operation_id.is_empty()
        && ticket.operation_id.len() <= 128
}

#[derive(Clone, Debug, PartialEq)]
pub enum VendorDecision {
    Opened(VendorLazyStockTicket, u32),
    Reserved(VendorLazyStockTicket),
    Adopted(VendorLazyStockTicket),
    Confirmed,
    BuyReserved(Box<VendorBuyReservation>),
    BuyRejected,
    BuyConfirmed(crate::InventoryTicket),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VendorCommandError {
    Lazy(GeneratorServiceError),
    Buy(VendorBuyError),
}

#[derive(Clone, Debug, PartialEq)]
pub struct VendorOutcome {
    pub correlation: u64,
    pub result: Result<VendorDecision, VendorCommandError>,
}

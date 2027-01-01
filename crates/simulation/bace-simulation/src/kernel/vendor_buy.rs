//! Simulation-owned Shop commerce reservations and exact receipt admission.
mod services;
use super::*;
use crate::ResidentVendorOrder;
use bace_economy::{
    VendorBuyQuote, VendorBuyQuoteError, VendorBuyRequest, VendorDefaultOffer, quote_default_buy,
};
use bace_gameplay_api::{ActionContext, InventoryRejection};
use bace_inventory::{
    InventoryItem, InventoryView, propose_vendor_purchase, propose_vendor_sale,
    select_vendor_currency_debits,
};
use std::collections::BTreeSet;

const PYREAL_TEMPLATE: u32 = 273;

/// Immutable accepted source evidence from the durable vendor adapter. The
/// source revision/hash must match the simulation owner's loaded Shop program.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VendorBuySource {
    pub vendor_expected_version: i64,
    pub revision: u64,
    pub hash: [u8; 32],
    pub sell_rate: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VendorBuyReservation {
    pub service_spell: Option<std::sync::Arc<crate::ItemExperienceRegistryChange>>,
    pub service_vital: Option<bace_entity::VitalMutation>,
    pub vendor: EntityId,
    pub marker: EntityId,
    pub actor_revision: u64,
    pub marker_expected_version: i64,
    pub marker_stock_revision: u64,
    pub vendor_expected_version: i64,
    pub source_revision: u64,
    pub source_hash: [u8; 32],
    pub operation_id: String,
    pub quote: VendorBuyQuote,
    pub inventory: crate::InventoryTicket,
    pub resident: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VendorBuyReceipt {
    pub vendor: EntityId,
    pub marker: EntityId,
    pub operation_id: String,
    pub marker_version: i64,
    pub marker_stock_revision: u64,
    pub inventory: crate::InventoryReceipt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VendorBuyError {
    Invalid,
    Unsupported,
    Stale,
    Busy,
    Use(crate::GeneratorServiceError),
    Quote(VendorBuyQuoteError),
    Inventory(InventoryRejection),
}

impl Kernel {
    pub fn vendor_buy_owns_inventory(&self, operation: u64) -> bool {
        self.generated_vendors.values().any(|vendor| {
            vendor
                .pending_buy
                .as_ref()
                .is_some_and(|buy| buy.inventory.operation == operation)
        })
    }

    /// Source-priced default items and empty bags. Request identities are checked
    /// against the accepted vendor stock; currency IDs come solely from the
    /// accepted inventory graph in pinned ACE traversal order.
    pub fn reserve_vendor_default_buy(
        &mut self,
        context: ActionContext,
        vendor: EntityId,
        source: VendorBuySource,
        requests: &[VendorBuyRequest],
        prepared: &[InventoryItem],
        operation_id: String,
    ) -> Result<VendorBuyReservation, VendorBuyError> {
        self.reserve_vendor_trade(
            context,
            vendor,
            source,
            requests,
            prepared,
            operation_id,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn reserve_vendor_trade(
        &mut self,
        context: ActionContext,
        vendor: EntityId,
        source: VendorBuySource,
        requests: &[VendorBuyRequest],
        prepared: &[InventoryItem],
        operation_id: String,
        trade: Option<ResidentVendorOrder>,
    ) -> Result<VendorBuyReservation, VendorBuyError> {
        let service = trade.as_ref().and_then(|order| order.service.as_deref());
        if vendor.0 == 0
            || source.vendor_expected_version <= 0
            || source.revision == 0
            || source.hash == [0; 32]
            || operation_id.is_empty()
            || operation_id.len() > 128
            || !operation_id.bytes().all(|byte| byte.is_ascii_graphic())
            || prepared.is_empty() != service.is_some()
            || prepared.len() > 1024
        {
            return Err(VendorBuyError::Invalid);
        }
        let owner = self
            .generated_vendors
            .get(&vendor)
            .ok_or(VendorBuyError::Stale)?;
        let loaded = owner.committed_lazy.as_ref().ok_or(VendorBuyError::Stale)?;
        if owner.pending_lazy.is_some()
            || owner.pending_buy.is_some()
            || !owner.lazy_loaded
            || owner.marker_version <= 0
        {
            return Err(VendorBuyError::Busy);
        }
        if loaded.vendor != vendor
            || loaded.vendor_expected_version > source.vendor_expected_version
            || loaded.source_revision != source.revision
            || loaded.source_hash != source.hash
            || loaded.stock_revision != owner.stock.revision()
            || owner.marker_stock_revision < owner.stock.revision()
            || owner.marker_version.checked_add(1).is_none()
            || owner.marker_stock_revision.checked_add(1).is_none()
        {
            return Err(VendorBuyError::Stale);
        }
        let sale = trade.as_ref().and_then(|order| order.sale.as_ref());
        let currency = trade
            .as_ref()
            .map_or(PYREAL_TEMPLATE, |order| order.currency);
        let quote = if let Some((rows, payout)) = sale {
            if currency != PYREAL_TEMPLATE
                || rows.is_empty()
                || requests.len() != rows.len()
                || *payout == 0
                || prepared.iter().try_fold(0u32, |sum, item| {
                    (item.template == PYREAL_TEMPLATE && item.unit_value == 1)
                        .then(|| sum.checked_add(item.stack))
                        .flatten()
                }) != Some(*payout)
            {
                return Err(VendorBuyError::Invalid);
            }
            VendorBuyQuote {
                stock_revision: owner.stock.revision(),
                lines: vec![],
                total_cost: *payout,
            }
        } else {
            let requested: BTreeSet<_> = requests.iter().map(|request| request.stock_id).collect();
            let offers = owner
                .stock
                .items()
                .iter()
                .filter(|stock| requested.contains(&stock.id))
                .map(|stock| {
                    offer(
                        stock,
                        owner.items.get(&stock.id),
                        owner.contents.get(&stock.id),
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            let quote = if let Some(spell) = service {
                let ([request], [offer]) = (requests, offers.as_slice()) else {
                    return Err(VendorBuyError::Invalid);
                };
                let stock = owner
                    .items
                    .get(&request.stock_id)
                    .ok_or(VendorBuyError::Invalid)?;
                if self.magic.busy(vendor)
                    || stock.weenie_type != 1
                    || !stock
                        .properties
                        .data_ids
                        .iter()
                        .any(|p| p.id == 28 && p.value == spell.spell.spell.id && p.value != 0)
                {
                    return Err(VendorBuyError::Invalid);
                }
                bace_economy::quote_vendor_service(&owner.stock, *request, *offer, source.sell_rate)
            } else {
                quote_default_buy(&owner.stock, requests, &offers, source.sell_rate, 1024)
            }
            .map_err(VendorBuyError::Quote)?;
            if quote.lines.is_empty() || quote.total_cost == 0 {
                return Err(VendorBuyError::Unsupported);
            }
            let expected: Vec<_> = quote
                .lines
                .iter()
                .flat_map(|line| line.stacks.iter().map(|&stack| (line.template, stack)))
                .collect();
            if expected.len() != prepared.len()
                || expected
                    .iter()
                    .zip(prepared)
                    .any(|(&(template, stack), item)| {
                        item.template != template || item.stack != stack
                    })
            {
                return Err(VendorBuyError::Invalid);
            }
            quote
        };
        let mut fresh_ids = BTreeSet::new();
        if prepared
            .iter()
            .any(|item| !fresh_ids.insert(item.id) || !self.available_generator_id(item.id))
        {
            return Err(VendorBuyError::Invalid);
        }
        let bags = if sale.is_none() {
            grant_bags(owner, &quote, prepared.iter())?
        } else {
            vec![]
        };
        let marker = loaded.marker;
        let marker_expected_version = owner.marker_version;
        let marker_stock_revision = owner.marker_stock_revision;
        self.authorize_vendor_use(context, vendor)
            .map_err(VendorBuyError::Use)?;
        let operation = self
            .stage_inventory(context.actor, |inventory| {
                let items: Vec<_> = inventory.items().cloned().collect();
                let containers: Vec<_> = inventory.containers().copied().collect();
                let view = || InventoryView {
                    items: &items,
                    containers: &containers,
                };
                let proposal = if let Some((rows, _)) = sale {
                    let debits = rows
                        .iter()
                        .zip(requests)
                        .map(|(row, request)| {
                            let current = inventory
                                .item(row.item)
                                .ok_or(InventoryRejection::InvalidState)?;
                            if row.item.0 != request.stock_id
                                || row.stack as i32 != request.amount
                                || current.revision != row.revision
                                || current.stack != row.stack
                                || current.unit_value != row.unit_value
                                || current.template == PYREAL_TEMPLATE
                            {
                                return Err(InventoryRejection::InvalidState);
                            }
                            Ok((row.item, row.stack))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    propose_vendor_sale(context.actor, &debits, prepared, view())?
                } else {
                    let debits = select_vendor_currency_debits(
                        context.actor,
                        currency,
                        quote.total_cost,
                        view(),
                    )?;
                    if service.is_some() {
                        bace_inventory::propose_take_items(context.actor, &debits, view())?
                    } else {
                        propose_vendor_purchase(
                            context.actor,
                            currency,
                            quote.total_cost,
                            &debits,
                            prepared,
                            view(),
                        )?
                    }
                };
                inventory.reserve(context.actor, proposal)
            })
            .map_err(VendorBuyError::Inventory)?;
        if let Err(error) = self.inventory.validate_grant_containers(
            &crate::InventoryReceipt {
                operation,
                revisions: vec![],
            },
            &bags,
        ) {
            self.reject_inventory_inner(operation)
                .map_err(VendorBuyError::Inventory)?;
            return Err(VendorBuyError::Inventory(error));
        }
        let actor_revision = match self.characters.reserve_vendor_buy(context.actor, operation) {
            Ok(revision) => revision,
            Err(()) => {
                self.reject_inventory_inner(operation)
                    .map_err(VendorBuyError::Inventory)?;
                return Err(VendorBuyError::Busy);
            }
        };
        if let Err(error) = self.inventory.claim(operation) {
            self.reject_inventory_inner(operation)
                .map_err(VendorBuyError::Inventory)?;
            self.characters
                .finish_vendor_buy(context.actor, operation, actor_revision, false)
                .map_err(|()| VendorBuyError::Stale)?;
            return Err(VendorBuyError::Inventory(error));
        }
        let Some(inventory) = self.inventory.pending_ticket(operation).cloned() else {
            self.reject_inventory_inner(operation)
                .map_err(VendorBuyError::Inventory)?;
            self.characters
                .finish_vendor_buy(context.actor, operation, actor_revision, false)
                .map_err(|()| VendorBuyError::Stale)?;
            return Err(VendorBuyError::Stale);
        };
        let mut ticket = VendorBuyReservation {
            service_spell: None,
            service_vital: None,
            vendor,
            marker,
            actor_revision,
            marker_expected_version,
            marker_stock_revision,
            vendor_expected_version: source.vendor_expected_version,
            source_revision: source.revision,
            source_hash: source.hash,
            operation_id,
            quote,
            inventory,
            resident: trade.is_some(),
        };
        if let Some(spell) = service
            && let Err(error) = self.prepare_vendor_service(&mut ticket, spell)
        {
            self.release_vendor_vital(operation);
            self.reject_inventory_inner(operation)
                .map_err(VendorBuyError::Inventory)?;
            self.characters
                .finish_vendor_buy(context.actor, operation, actor_revision, false)
                .map_err(|()| VendorBuyError::Stale)?;
            return Err(error);
        }
        let Some(owner) = self.generated_vendors.get_mut(&vendor) else {
            self.release_vendor_vital(operation);
            self.reject_inventory_inner(operation)
                .map_err(VendorBuyError::Inventory)?;
            self.characters
                .finish_vendor_buy(context.actor, operation, actor_revision, false)
                .map_err(|()| VendorBuyError::Stale)?;
            return Err(VendorBuyError::Stale);
        };
        owner.pending_buy = Some(Box::new(ticket.clone()));
        Ok(ticket)
    }

    pub(super) fn validate_vendor_buy_snapshot(
        &self,
        binding: bace_gameplay_api::CharacterBinding,
        operation: u64,
        revision: u64,
    ) -> bool {
        operation != 0
            && self.generated_vendors.values().any(|vendor| {
                vendor.pending_buy.as_ref().is_some_and(|buy| {
                    buy.inventory.operation == operation
                        && buy.inventory.actor == binding.actor
                        && buy.actor_revision == revision
                        && self.characters.vendor_buy_operation(binding.actor) == Some(operation)
                        && self.inventory.pending_ticket(operation) == Some(&buy.inventory)
                        && self.inventory.reserved(binding.actor)
                })
            })
    }

    /// Only a definite durable rejection may release this joint reservation.
    /// Timeouts and uncertain commits keep the ticket and every item held.
    pub fn reject_vendor_buy(
        &mut self,
        ticket: &VendorBuyReservation,
    ) -> Result<(), VendorBuyError> {
        if self
            .generated_vendors
            .get(&ticket.vendor)
            .and_then(|owner| owner.pending_buy.as_deref())
            != Some(ticket)
        {
            return Err(VendorBuyError::Stale);
        }
        self.reject_inventory_inner(ticket.inventory.operation)
            .map_err(VendorBuyError::Inventory)?;
        self.release_vendor_vital(ticket.inventory.operation);
        self.characters
            .finish_vendor_buy(
                ticket.inventory.actor,
                ticket.inventory.operation,
                ticket.actor_revision,
                false,
            )
            .map_err(|()| VendorBuyError::Stale)?;
        self.generated_vendors
            .get_mut(&ticket.vendor)
            .ok_or(VendorBuyError::Stale)?
            .pending_buy = None;
        Ok(())
    }

    /// Called only after one exact VendorStockOperation receipt verifies the
    /// marker and every player/item participant. No packet publication occurs.
    pub fn confirm_vendor_buy_committed(
        &mut self,
        ticket: &VendorBuyReservation,
        receipt: &VendorBuyReceipt,
    ) -> Result<crate::InventoryTicket, VendorBuyError> {
        let owner = self
            .generated_vendors
            .get(&ticket.vendor)
            .ok_or(VendorBuyError::Stale)?;
        if owner.pending_buy.as_deref() != Some(ticket)
            || owner.stock.revision() != ticket.quote.stock_revision
            || owner.marker_version != ticket.marker_expected_version
            || owner.marker_stock_revision != ticket.marker_stock_revision
            || receipt.vendor != ticket.vendor
            || receipt.marker != ticket.marker
            || receipt.operation_id != ticket.operation_id
            || Some(receipt.marker_version)
                != ticket
                    .marker_expected_version
                    .checked_add(i64::from(!ticket.resident))
            || Some(receipt.marker_stock_revision)
                != ticket
                    .marker_stock_revision
                    .checked_add(u64::from(!ticket.resident))
            || receipt.inventory.operation != ticket.inventory.operation
            || self.characters.vendor_buy_operation(ticket.inventory.actor)
                != Some(ticket.inventory.operation)
            || self
                .characters
                .get(ticket.inventory.actor)
                .is_none_or(|character| character.revision() != ticket.actor_revision)
        {
            return Err(VendorBuyError::Stale);
        }
        let bags = if ticket.quote.lines.is_empty() {
            vec![]
        } else {
            grant_bags(
                owner,
                &ticket.quote,
                ticket
                    .inventory
                    .proposal
                    .changes
                    .iter()
                    .filter(|c| c.before.is_none())
                    .map(|c| &c.after),
            )?
        };
        self.validate_vendor_service(ticket)?;
        let adopted = self
            .confirm_inventory_committed_with_containers(&receipt.inventory, &bags)
            .map_err(VendorBuyError::Inventory)?;
        self.adopt_vendor_service(ticket)?;
        self.characters
            .finish_vendor_buy(
                ticket.inventory.actor,
                ticket.inventory.operation,
                ticket.actor_revision,
                true,
            )
            .map_err(|()| VendorBuyError::Stale)?;
        let owner = self
            .generated_vendors
            .get_mut(&ticket.vendor)
            .ok_or(VendorBuyError::Stale)?;
        owner.marker_version = receipt.marker_version;
        owner.marker_stock_revision = receipt.marker_stock_revision;
        owner.pending_buy = None;
        Ok(adopted)
    }
}

// Reconstruct dimensions from the immutable stock owner on both sides of
// the save fence. A fresh inventory item alone cannot authorize a container.
fn grant_bags<'a>(
    owner: &super::vendor_generators::GeneratedVendor,
    quote: &VendorBuyQuote,
    mut prepared: impl Iterator<Item = &'a InventoryItem>,
) -> Result<Vec<bace_inventory::InventoryContainer>, VendorBuyError> {
    let mut bags = Vec::new();
    for line in &quote.lines {
        let source = owner
            .items
            .get(&line.stock_id)
            .ok_or(VendorBuyError::Stale)?;
        let is_bag = source.weenie_type == 21;
        for &stack in &line.stacks {
            let item = prepared.next().ok_or(VendorBuyError::Invalid)?;
            if item.template != source.weenie_id
                || item.stack != stack
                || is_bag != item.is_container
            {
                return Err(VendorBuyError::Invalid);
            }
            if !is_bag {
                continue;
            }
            let stock = owner
                .contents
                .get(&line.stock_id)
                .ok_or(VendorBuyError::Stale)?;
            let [container] = stock.containers.as_slice() else {
                return Err(VendorBuyError::Unsupported);
            };
            let capacity = |id| {
                source
                    .properties
                    .ints
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.value)
            };
            if !stock.items.is_empty()
                || container.id.0 != line.stock_id
                || !item.pack_slot
                || stack != 1
                || !(1..=1024).contains(&container.slots)
                || capacity(6) != Some(container.slots as i32)
                || capacity(7).unwrap_or(0) != container.pack_slots as i32
            {
                return Err(VendorBuyError::Unsupported);
            }
            bags.push(bace_inventory::InventoryContainer {
                id: item.id,
                revision: 1,
                generation: 1,
                open: true,
                accessible: true,
                burden_limit: u64::MAX,
                ..*container
            });
        }
    }
    if prepared.next().is_some() {
        return Err(VendorBuyError::Invalid);
    }
    Ok(bags)
}

fn offer(
    stock: &bace_economy::VendorStockItem,
    source: Option<&std::sync::Arc<bace_content::WeenieV1>>,
    contents: Option<&crate::VendorContents>,
) -> Result<VendorDefaultOffer, VendorBuyError> {
    let source = source.ok_or(VendorBuyError::Stale)?;
    let contents = contents.ok_or(VendorBuyError::Stale)?;
    if source.weenie_id != stock.template
        || !contents.items.is_empty()
        || if source.weenie_type == 21 {
            !matches!(contents.containers.as_slice(),[bag] if bag.id.0==stock.id)
                || !source.properties.create_list.is_empty()
                || !source.properties.generators.is_empty()
        } else {
            !contents.containers.is_empty()
        }
        || matches!(source.weenie_type, 10 | 12 | 15 | 20 | 61 | 69 | 71)
    {
        return Err(VendorBuyError::Unsupported);
    }
    let int = |id| {
        source
            .properties
            .ints
            .iter()
            .find(|property| property.id == id)
            .map(|property| property.value)
    };
    let max = int(11);
    if max.is_some_and(|value| value < 0) {
        return Err(VendorBuyError::Invalid);
    }
    let maximum_stack = max.filter(|value| *value > 0).map(|value| value as u32);
    Ok(VendorDefaultOffer {
        stock_id: stock.id,
        template: stock.template,
        value: int(19).unwrap_or(0),
        stack_unit_value: int(15).unwrap_or(0),
        maximum_stack,
        promissory_note: int(1) == Some(0x0004_0000),
        vendor_service: source
            .properties
            .bools
            .iter()
            .any(|property| property.id == 51 && property.value),
        unique: false,
    })
}

#[cfg(test)]
mod tests;

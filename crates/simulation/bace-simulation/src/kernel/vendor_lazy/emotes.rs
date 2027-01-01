//! ACE 47edade3 Vendor.ApproachVendor / CheckClose, EmoteManager.DoVendorEmote.
//! Shop speech and motions are consequences of admitted operations. They never
//! substitute for a stock or inventory receipt.
use super::*;
use bace_emotes::{NativeError, NativeTrigger};

const CLOSE_TICKS: u64 = 45;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Visit {
    Open = 1,
    Close = 2,
    Sell = 3,
    Buy = 4,
}

#[derive(Default)]
pub(in crate::kernel) struct VendorVisits {
    // One timer per open shop, independent of its number of clients.
    latest: BTreeMap<EntityId, (CharacterBinding, u64)>,
    due: BTreeSet<(u64, EntityId)>,
    error: Option<(EntityId, NativeError)>,
}

impl VendorVisits {
    fn opened(&mut self, vendor: EntityId, customer: CharacterBinding, tick: u64) {
        let check = tick.saturating_add(CLOSE_TICKS);
        let (last, due) = self.latest.entry(vendor).or_insert((customer, check));
        *last = customer;
        self.due.insert((*due, vendor));
    }
    fn remove(&mut self, vendor: EntityId) {
        if let Some((_, due)) = self.latest.remove(&vendor) {
            self.due.remove(&(due, vendor));
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct VendorCue {
    vendor: EntityId,
    customer: CharacterBinding,
    visit: Visit,
}

impl Kernel {
    pub(in crate::kernel) fn remove_vendor_shop(&mut self, vendor: EntityId) {
        self.vendor_visits.remove(vendor);
        self.generated_vendors.remove(&vendor);
    }

    pub(in crate::kernel) fn detach_vendor_customer(&mut self, binding: CharacterBinding) {
        let visits = &mut self.vendor_visits;
        visits.latest.retain(|&vendor, &mut (customer, due)| {
            if customer == binding {
                visits.due.remove(&(due, vendor));
                return false;
            }
            true
        });
    }

    pub(super) fn vendor_cue(&self, action: &VendorAction) -> Option<VendorCue> {
        let (vendor, context) = match action {
            VendorAction::OpenResident {
                vendor, context, ..
            } => (*vendor, *context),
            VendorAction::Adopt { batch, context, .. }
            | VendorAction::Reserve { batch, context } => (batch.vendor, *context),
            VendorAction::Confirm(receipt) => {
                let pending = self
                    .generated_vendors
                    .get(&receipt.vendor)?
                    .pending_lazy
                    .as_ref()?;
                return Some(VendorCue {
                    vendor: receipt.vendor,
                    customer: pending.opener?,
                    visit: Visit::Open,
                });
            }
            VendorAction::ConfirmBuy { ticket, .. } => {
                // Only a validated sale has an empty purchase quote. A service
                // has a stock line even though it creates no physical item.
                let visit = if ticket.quote.lines.is_empty() {
                    Visit::Sell
                } else {
                    Visit::Buy
                };
                return Some(VendorCue {
                    vendor: ticket.vendor,
                    customer: self.characters.entered_binding(ticket.inventory.actor)?,
                    visit,
                });
            }
            _ => return None,
        };
        Some(VendorCue {
            vendor,
            customer: CharacterBinding {
                actor: context.actor,
                account: context.account,
                session: context.session,
            },
            visit: Visit::Open,
        })
    }

    pub(super) fn adopt_vendor_cue(&mut self, cue: VendorCue, decision: &VendorDecision) {
        if matches!(decision, VendorDecision::Reserved(_)) {
            // Only a later first successful receipt may emit Open. A replay
            // has no pending opener and cannot repeat the script.
            if let Some(pending) = self
                .generated_vendors
                .get_mut(&cue.vendor)
                .and_then(|v| v.pending_lazy.as_mut())
            {
                pending.opener = Some(cue.customer);
            }
            return;
        }
        if self.characters.entered_binding(cue.customer.actor) != Some(cue.customer) {
            return;
        }
        if cue.visit == Visit::Open {
            self.vendor_visits
                .opened(cue.vendor, cue.customer, self.tick);
        }
        self.fire_vendor_emote(cue);
    }

    fn fire_vendor_emote(&mut self, cue: VendorCue) {
        let trigger = NativeTrigger {
            category: 2,
            vendor: Some(cue.visit as i32),
            ..Default::default()
        };
        let result = self
            .npcs
            .monster_emote_invocation(cue.vendor, cue.customer.actor, trigger)
            .and_then(|invocation| {
                let Some(inv) = invocation else {
                    return Ok(false);
                };
                self.start_npc_emote(
                    inv.actor,
                    inv.target,
                    inv.trigger,
                    inv.event,
                    inv.operation,
                    false,
                )
            });
        // Decline an unrelated invocation while another source workflow owns
        // its context. Never replace its target or interrupt a pending receipt.
        if let Err(error) = result
            && error != NativeError::Busy
        {
            self.vendor_visits.error.get_or_insert((cue.vendor, error));
        }
    }

    pub(in crate::kernel) fn check_vendor_departures(&mut self, rejected: &mut Vec<String>) {
        // The active timer set is bounded by resident shop capacity. Limit
        // close work per step too, retaining unvisited deadlines in order.
        for _ in 0..64 {
            let Some(&(due, vendor)) = self.vendor_visits.due.first() else {
                break;
            };
            if due > self.tick {
                break;
            }
            self.vendor_visits.due.pop_first();
            let Some((customer, _)) = self.vendor_visits.latest.remove(&vendor) else {
                continue;
            };
            if self.characters.entered_binding(customer.actor) != Some(customer)
                || !self.generated_vendors.contains_key(&vendor)
            {
                continue;
            }
            let Ok(radius) = self.vendor_use_radius(vendor) else {
                continue;
            };
            match crate::kernel::world_use::within_use_radius(
                &self.world,
                customer.actor,
                vendor,
                radius as f32,
            ) {
                Ok(true) => self.vendor_visits.opened(vendor, customer, self.tick),
                Ok(false) => self.fire_vendor_emote(VendorCue {
                    vendor,
                    customer,
                    visit: Visit::Close,
                }),
                Err(_) => {}
            }
        }
        if let Some((id, error)) = self.vendor_visits.error.take() {
            rejected.push(format!("vendor {} emote: {error:?}", id.0));
        }
    }
}

#[cfg(test)]
mod tests;

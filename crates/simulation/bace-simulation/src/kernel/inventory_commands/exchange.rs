//! Session-fenced player gifts and negotiated trades. The shared placement
//! journal owns the atomic write, the simulation owns offers and both bags.
mod approach;
mod dequip;
pub(super) use dequip::HandInGear;
mod feedback;
mod ownership;
use super::*;
use crate::{ExchangeAction as A, ExchangeCommand, ExchangeDecision as D, ExchangeNotice as N};
pub(super) use approach::GiftApproach;
use bace_economy::trading::TradeError;
use bace_inventory::{ExchangeOffer, InventoryView};
pub(super) use ownership::Hold;

impl Kernel {
    fn reserve_offer(
        &mut self,
        parties: [CharacterBinding; 2],
        offer: ExchangeOffer,
    ) -> Result<(), E> {
        if offer.item_ids().any(|id| self.inventory.reserved(id)) {
            return Err(E::Busy);
        }
        let ids: Vec<_> = offer.item_ids().collect();
        self.inventory_commands
            .trades
            .add(parties, offer)
            .map_err(|error| match error {
                TradeError::Full => E::Capacity,
                TradeError::Missing => E::NotBound,
                _ => E::TradeReserved,
            })?;
        for id in ids {
            self.inventory.set_trade_reserved(id, true);
        }
        Ok(())
    }
    fn release_offers(&mut self, parties: [CharacterBinding; 2]) -> Result<(), E> {
        for id in self
            .inventory_commands
            .trades
            .offered_items(parties)
            .map_err(|_| E::NotBound)?
        {
            self.inventory.set_trade_reserved(id, false);
        }
        Ok(())
    }
    fn exchange_reach(&self, parties: [CharacterBinding; 2]) -> Result<(), E> {
        let [a, b] = parties.map(|p| p.actor);
        let (cell, from) = self.world.actor_state(a).map_err(|_| E::MissingGeometry)?;
        let (other, _) = self.world.actor_state(b).map_err(|_| E::MissingGeometry)?;
        if cell != other && !matches!(self.world.cells_share_visibility(cell, other), Ok(true)) {
            return Err(E::OutOfRange);
        }
        let (to, _) = self
            .world
            .actor_in_frame(b, cell)
            .map_err(|_| E::MissingGeometry)?;
        let shape = |id| {
            self.world
                .body(id)
                .ok()
                .and_then(|body| body.collision_shape())
                .ok_or(E::MissingGeometry)
        };
        let first = shape(a)?;
        let second = shape(b)?;
        let radius = |s: &bace_physics::CollisionShape| {
            s.nominal_radius().unwrap_or_else(|| s.horizontal_radius())
        };
        let start = from.position();
        // GDLE TradeManager.CheckDistance uses one metre between surfaces.
        let allowed = radius(first) + radius(second) + 1.;
        if (to - start).length_squared() >= allowed * allowed {
            return Err(E::OutOfRange);
        }
        let mid = |h| bace_geometry::Vec3::new(0., 0., h * 0.5);
        if !matches!(
            self.world.segment_clear(
                cell,
                start + mid(first.height()),
                to + mid(second.height()),
                Some(b.0),
            ),
            Ok(true)
        ) {
            return Err(E::Obstructed);
        }
        Ok(())
    }

    pub(super) fn exchange_command(&mut self, command: ExchangeCommand) -> Result<D, E> {
        let ExchangeCommand {
            parties,
            sequence,
            action,
        } = command;
        let [actor, peer] = parties.map(|b| b.actor);
        let notice = |value| Ok(D::Notice(value));
        let action = match action {
            A::PrepareEffects { operation, inputs } => {
                return self.prepare_exchange_effects(parties, operation, inputs);
            }
            A::PreparePhysical {
                operation,
                prepared,
            } => {
                return self.prepare_exchange_physical(parties, operation, prepared);
            }
            other => other,
        };
        let settling = match &action {
            A::Commit(r) => Some(r.operation),
            A::Reject(id) => Some(*id),
            _ => None,
        };
        if let Some(id) = settling {
            let held = self
                .inventory_commands
                .exchange_holds
                .get(&id)
                .ok_or(E::InvalidState)?;
            if held.parties != parties
                || (held.trade && !self.inventory_commands.trades.paired(parties))
            {
                return Err(E::OwnershipMismatch);
            }
            let trade = held.trade;
            let mut motions = Vec::new();
            let outcome = if let A::Commit(receipt) = action {
                self.confirm_inventory_committed_inner(&receipt)?;
                let hold = self
                    .inventory_commands
                    .exchange_holds
                    .remove(&id)
                    .expect("validated exchange");
                motions = self.adopt_exchange_ownership(hold);
                N::Committed
            } else {
                self.reject_inventory_inner(id)?;
                self.inventory_commands.exchange_holds.remove(&id);
                N::RolledBack
            };
            if trade {
                self.inventory_commands
                    .trades
                    .reset(parties)
                    .expect("held trade validated");
            }
            return if motions.is_empty() {
                notice(outcome)
            } else {
                Ok(D::Committed { motions })
            };
        }
        if self
            .inventory_commands
            .exchange_holds
            .values()
            .any(|hold| hold.parties.iter().any(|p| parties.contains(p)))
        {
            return Err(E::DurabilityPending);
        }
        if let A::Close = action {
            self.release_offers(parties)?;
            self.inventory_commands
                .trades
                .close(parties)
                .map_err(|_| E::OwnershipMismatch)?;
            return notice(N::Closed);
        }
        let is_gift = matches!(action, A::Give { .. });
        if let A::Give { item, amount, .. } = action {
            // The original sequence was authenticated before starting movement.
            self.consume_gift_approach(parties, sequence, item, amount)?;
        }
        let request = matches!(action, A::Open | A::Give { .. });
        if !request && !self.inventory_commands.trades.paired(parties) {
            return Err(E::NotBound);
        }
        let olthoi = [actor, peer]
            .into_iter()
            .find(|&id| self.social_presence(id).is_some_and(|p| p.olthoi));
        let valid = parties.iter().all(|b| {
            self.characters.entered_binding(b.actor) == Some(*b)
                && !self.world.is_in_portal_transit(b.actor)
                && !self.world.actor_region_dormant(b.actor)
                && !self.player_death_pending(b.actor)
                && self
                    .world
                    .combatant(b.actor)
                    .is_some_and(|c| c.health() > 0)
        });
        let peace = is_gift
            || parties
                .iter()
                .all(|b| self.world.combatant(b.actor).is_some_and(|c| c.mode() == 1));
        let reach = self.exchange_reach(parties);
        if !valid || olthoi.is_some() || !peace || reach.is_err() {
            if !request {
                self.release_offers(parties)?;
                self.inventory_commands
                    .trades
                    .close(parties)
                    .map_err(|_| E::NotBound)?;
                return notice(if valid && !peace {
                    N::EnteredCombat
                } else {
                    N::Closed
                });
            }
            if request
                && valid
                && let Some(id) = olthoi
            {
                return notice(N::Olthoi(id));
            }
            if !valid || olthoi.is_some() {
                return Err(E::AccessDenied);
            }
            if !peace {
                return notice(N::Refused(0x455));
            }
            reach?;
        }
        if matches!(action, A::Check) {
            return notice(N::Unchanged);
        }
        let [sender, recipient] = parties;
        if !is_gift {
            self.characters
                .authorize(
                    bace_gameplay_api::ActionContext {
                        account: sender.account,
                        session: sender.session,
                        actor,
                        sequence,
                    },
                    true,
                )
                .map_err(|_| E::StaleSequence)?;
        }
        // ACE Player_Trade.cs:121–143 clears both confirmations even when
        // the named item is absent. Busy and failed previews are refusals too.
        if matches!(action, A::Add(_) | A::RefuseAdd) {
            self.inventory_commands
                .trades
                .begin_offer(parties)
                .map_err(|_| E::NotBound)?;
            if matches!(action, A::RefuseAdd) {
                return notice(N::Refused(0x450));
            }
        }
        let options = self
            .character_ui(recipient.actor)
            .ok_or(E::NotBound)?
            .options1;
        if is_gift && options & 0x40 == 0 {
            return Err(E::AccessDenied);
        }
        if matches!(action, A::Open) {
            if options & 0x20000 != 0 {
                return notice(N::Refused(0x44c));
            }
            return notice(
                if self
                    .inventory_commands
                    .trades
                    .open(parties, self.inventory_commands.capacity)
                    .is_err()
                {
                    N::Refused(0x44f)
                } else {
                    N::Opened
                },
            );
        }
        if matches!(action, A::Reset | A::Decline) {
            if matches!(action, A::Reset) {
                self.release_offers(parties)?;
                self.inventory_commands
                    .trades
                    .reset(parties)
                    .map_err(|_| E::NotBound)?;
                return notice(N::Reset);
            }
            self.inventory_commands
                .trades
                .decline(parties)
                .map_err(|_| E::NotBound)?;
            return notice(N::Declined);
        }
        // Player_Trade.cs:196–221 checks busy state only on mutual consent.
        let accepted = if matches!(action, A::Accept) {
            match self.inventory_commands.trades.accept(parties) {
                Ok(None) => return notice(N::Accepted),
                Ok(Some(offers)) => Some(offers),
                Err(TradeError::Empty) => return notice(N::Refused(0x459)),
                _ => return Err(E::InvalidState),
            }
        } else {
            None
        };
        if let Some(busy) = [actor, peer].into_iter().find(|&id| {
            self.inventory.reserved(id)
                || self.characters.reserved(id)
                || self.npcs.reserved(id)
                || self.housing.reserved(id)
                || self.recall_busy(id)
                || self.magic.busy(id)
                || self.combat.active(id)
                || self.equipment_mana_pending(id)
                || self.world.motion_busy(id)
                || self.portals.reserved(id)
        }) {
            if accepted.is_some() {
                self.release_offers(parties)?;
                self.inventory_commands
                    .trades
                    .reset(parties)
                    .map_err(|_| E::NotBound)?;
                return notice(N::Busy(busy));
            }
            return Err(E::Busy);
        }
        if is_gift
            && (self.inventory_commands.trades.trading(actor)
                || self.inventory_commands.trades.trading(peer))
        {
            return Err(E::TradeReserved);
        }
        self.prepare_inventory_time()?;
        let mut items = Vec::new();
        let mut containers = Vec::new();
        for id in [actor, peer] {
            containers.push(*self.inventory.container(id).ok_or(E::MissingContainer)?);
            for item in self.inventory.owned_items(id) {
                if items.len() >= 2046 {
                    return Err(E::Capacity);
                }
                items.push(item.clone());
                if item.is_container {
                    containers.push(
                        *self
                            .inventory
                            .container(item.id)
                            .ok_or(E::MissingContainer)?,
                    );
                }
            }
        }
        let view = InventoryView {
            items: &items,
            containers: &containers,
        };
        let (offers, fresh) = match action {
            A::Give {
                item,
                amount,
                fresh,
            } => {
                if let Some(value) = fresh.as_ref() {
                    self.validate_split_identity(value.id)?;
                }
                (
                    [
                        vec![view.exchange_offer(actor, item, Some(amount))?],
                        vec![],
                    ],
                    fresh,
                )
            }
            A::Add(item) => {
                let offer = view.exchange_offer(actor, item, None)?;
                view.check_exchange_uniques(peer, &offer)?;
                self.reserve_offer(parties, offer)?;
                return notice(N::Added(item));
            }
            A::Accept => (accepted.ok_or(E::InvalidState)?, None),
            _ => return Err(E::InvalidState),
        };
        // In one simulation turn swap the live offer locks for both parties'
        // placement reservation. Failed preflight clears the whole window.
        if !is_gift {
            self.release_offers(parties)?;
            for item in &mut items {
                // Only clear flags released by this pair. Any unrelated
                // reservation remains authoritative during final preflight.
                if item.trade_reserved {
                    item.trade_reserved = self
                        .inventory
                        .item(item.id)
                        .is_some_and(|i| i.trade_reserved);
                }
            }
        }
        let view = InventoryView {
            items: &items,
            containers: &containers,
        };
        let result = view
            .propose_exchange([actor, peer], [&offers[0], &offers[1]], fresh)
            .and_then(|plan| {
                let mut hold =
                    self.prepare_exchange_ownership(parties, !is_gift, &plan.transfers)?;
                let operation = self
                    .stage_inventory(actor, |inventory| inventory.reserve(actor, plan.proposal))?;
                if let Err(error) = self.inventory.claim(operation).and_then(|_| {
                    hold.dequips =
                        self.reserve_exchange_dequips(parties, operation, &plan.transfers)?;
                    Ok(())
                }) {
                    self.reject_inventory_inner(operation)?;
                    return Err(error);
                }
                let wearers = hold.wearers();
                self.inventory_commands
                    .exchange_holds
                    .insert(operation, hold);
                let ticket = self
                    .inventory
                    .pending_ticket(operation)
                    .expect("just reserved")
                    .clone();
                Ok(D::Pending {
                    ticket,
                    transfers: plan.transfers,
                    burden: plan.burden,
                    wearers,
                })
            });
        if let Err(error) = &result
            && !is_gift
        {
            self.inventory_commands
                .trades
                .reset(parties)
                .map_err(|_| E::NotBound)?;
            if matches!(error, E::Burden | E::Capacity)
                && let Some(reason) = feedback::inventory_limit(view, [actor, peer], &offers)
            {
                return notice(reason);
            }
            return notice(N::RolledBack);
        }
        result
    }
}

#[cfg(test)]
mod tests;

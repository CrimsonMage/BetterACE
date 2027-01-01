//! Pinned ACE Player_Inventory.cs:3190–3257 and Player_Move.cs:37–126.
//! Bind one authenticated request to the two live bodies. Neither walking
//! nor having arrived grants authority to move an item without final checks.
use super::*;
use crate::kernel::world_use::{WorldApproach, within_use_radius};
use bace_gameplay_api::ActionContext;

const TIMEOUT: u64 = 15 * 30;

pub(in crate::kernel::inventory_commands) struct GiftApproach {
    correlation: u64,
    parties: [CharacterBinding; 2],
    sequence: u32,
    item: EntityId,
    amount: u32,
    revision: u64,
    epochs: [u16; 2],
    movement: WorldApproach,
    cancelled: bool,
    arrived: Option<u64>,
}

impl GiftApproach {
    // A body created on relog starts a fresh controller sequence. An old
    // request must never clear the new session's matching MoveTo token.
    fn stop(&mut self, world: &mut bace_world::World, current: Option<CharacterBinding>) {
        if current == Some(self.parties[0]) {
            self.movement.stop(world, self.parties[0].actor);
        }
        self.movement.control = None;
    }

    pub(in crate::kernel::inventory_commands) fn pending(&self) -> bool {
        self.arrived.is_none()
    }
}

impl Kernel {
    // A cancelled callback and a successful callback share one correlation.
    // Never enqueue a second reply when cancellation races arrival.
    pub(in crate::kernel::inventory_commands) fn begin_gift_command(
        &mut self,
        correlation: u64,
        command: &ExchangeCommand,
    ) -> Option<Result<(), E>> {
        match command.action {
            A::ApproachGift { item, amount } => Some(self.begin_gift_approach(
                correlation,
                command.parties,
                command.sequence,
                item,
                amount,
            )),
            A::CancelGiftApproach => {
                if self.inventory_commands.gift_approaches.iter().any(|g| {
                    g.parties == command.parties
                        && g.sequence == command.sequence
                        && g.correlation == correlation
                }) {
                    self.cancel_gift_approach(command.parties[0].actor);
                }
                Some(Ok(()))
            }
            _ => None,
        }
    }

    fn gift_epoch(&self, binding: CharacterBinding) -> Result<u16, E> {
        let id = binding.actor;
        if self.characters.entered_binding(id) != Some(binding)
            || self.world.is_in_portal_transit(id)
            || self.world.actor_region_dormant(id)
            || self.player_death_pending(id)
            || self.world.combatant(id).is_none_or(|c| c.health() == 0)
        {
            return Err(E::StaleSnapshot);
        }
        self.world
            .actor_state(id)
            .map(|(_, s)| s.epoch())
            .map_err(|_| E::MissingGeometry)
    }

    fn begin_gift_approach(
        &mut self,
        correlation: u64,
        parties: [CharacterBinding; 2],
        sequence: u32,
        item: EntityId,
        amount: u32,
    ) -> Result<(), E> {
        let [sender, target] = parties;
        let actor = sender.actor;
        let epochs = [self.gift_epoch(sender)?, self.gift_epoch(target)?];
        self.characters
            .authorize(
                ActionContext {
                    actor,
                    session: sender.session,
                    account: sender.account,
                    sequence,
                },
                true,
            )
            .map_err(|_| E::StaleSequence)?;
        if self.inventory.reserved(actor)
            || self.characters.reserved(actor)
            || self.world.motion_busy(actor)
            || self.recall_busy(actor)
            || self.magic.busy(actor)
            || self.combat.active(actor)
        {
            return Err(E::Busy);
        }
        if amount == 0 {
            return Err(E::InvalidCount);
        }
        let source = self.inventory.item(item).ok_or(E::MissingItem)?;
        if !self.inventory.owned(actor, item) {
            return Err(E::OwnershipMismatch);
        }
        if amount > source.stack || source.is_container && amount != source.stack {
            return Err(E::InvalidCount);
        }
        if source.trade_reserved || self.inventory_commands.trades.trading(actor) {
            return Err(E::TradeReserved);
        }
        let walks = &mut self.inventory_commands.gift_approaches;
        walks.retain(|g| g.pending() || g.parties[0].actor != actor);
        if walks.len() >= self.inventory_commands.capacity.min(64)
            || walks.iter().any(|g| g.parties[0].actor == actor)
        {
            return Err(E::Busy);
        }
        walks.push_back(GiftApproach {
            correlation,
            parties,
            sequence,
            item,
            amount,
            revision: source.revision,
            epochs,
            movement: WorldApproach::new(self.tick),
            cancelled: false,
            arrived: None,
        });
        Ok(())
    }

    pub(in crate::kernel) fn cancel_gift_approach(&mut self, actor: EntityId) {
        if let Some(gift) = self
            .inventory_commands
            .gift_approaches
            .iter_mut()
            .find(|g| g.parties[0].actor == actor)
        {
            gift.stop(&mut self.world, self.characters.entered_binding(actor));
            gift.cancelled = true;
        }
    }

    fn validate_gift_approach(&self, gift: &GiftApproach) -> Result<(), E> {
        let [sender, target] = gift.parties;
        if gift.cancelled
            || [self.gift_epoch(sender)?, self.gift_epoch(target)?] != gift.epochs
            || self
                .inventory
                .item(gift.item)
                .is_none_or(|i| i.revision != gift.revision || i.trade_reserved)
            || !self.inventory.owned(sender.actor, gift.item)
        {
            return Err(E::StaleSnapshot);
        }
        Ok(())
    }

    pub(super) fn consume_gift_approach(
        &mut self,
        parties: [CharacterBinding; 2],
        sequence: u32,
        item: EntityId,
        amount: u32,
    ) -> Result<(), E> {
        let walks = &mut self.inventory_commands.gift_approaches;
        let index = walks
            .iter()
            .position(|g| {
                g.arrived.is_some()
                    && g.parties == parties
                    && g.sequence == sequence
                    && g.item == item
                    && g.amount == amount
            })
            .ok_or(E::StaleSnapshot)?;
        let gift = walks.remove(index).expect("matched arrival");
        self.validate_gift_approach(&gift)
    }

    pub(in crate::kernel) fn step_gift_approaches(&mut self) {
        for _ in 0..self.inventory_commands.gift_approaches.len() {
            let mut gift = self
                .inventory_commands
                .gift_approaches
                .pop_front()
                .expect("bounded walk");
            let actor = gift.parties[0].actor;
            if let Some(tick) = gift.arrived {
                // Cold preparation may fail without a second request. Retain
                // no control, lease, or inventory reservation while it runs.
                if !gift.cancelled
                    && self.tick.saturating_sub(tick) < TIMEOUT
                    && self.characters.entered_binding(actor) == Some(gift.parties[0])
                {
                    self.inventory_commands.gift_approaches.push_back(gift);
                }
                continue;
            }
            if self.inventory_commands_backpressured() {
                gift.stop(&mut self.world, self.characters.entered_binding(actor));
                gift.cancelled = true;
                self.inventory_commands.gift_approaches.push_back(gift);
                continue;
            }
            let result = self.advance_gift(&mut gift);
            if matches!(result, Ok(false)) {
                self.inventory_commands.gift_approaches.push_back(gift);
                continue;
            }
            gift.stop(&mut self.world, self.characters.entered_binding(actor));
            self.inventory_commands
                .outcomes
                .push_back(InventoryOutcome {
                    correlation: gift.correlation,
                    result: result
                        .map(|_| InventoryDecision::Exchange(Box::new(D::Notice(N::Unchanged)))),
                });
            if result.is_ok() {
                gift.arrived = Some(self.tick);
                self.inventory_commands.gift_approaches.push_back(gift);
            }
        }
    }

    fn advance_gift(&mut self, gift: &mut GiftApproach) -> Result<bool, E> {
        self.validate_gift_approach(gift)?;
        let [actor, target] = gift.parties.map(|p| p.actor);
        let (cell, state) = self
            .world
            .actor_state(actor)
            .map_err(|_| E::MissingGeometry)?;
        let (other, _) = self
            .world
            .actor_state(target)
            .map_err(|_| E::MissingGeometry)?;
        if self.tick.saturating_sub(gift.movement.started_tick) >= TIMEOUT
            || cell != other
                && !self
                    .world
                    .cells_share_visibility(cell, other)
                    .unwrap_or(false)
            || self.magic.busy(actor)
            || self.combat.active(actor)
            || self.recall_busy(actor)
            || self.world.motion_busy(actor)
            || !state.grounded()
        {
            return Err(E::StaleSnapshot);
        }
        let body = self.world.body(actor).map_err(|_| E::MissingGeometry)?;
        if body.server_move() != gift.movement.control
            || body.server_turn() != gift.movement.control
        {
            return Err(E::StaleSnapshot);
        }
        let radius = if self.world.combatant(actor).is_some_and(|c| c.mode() == 8) {
            0.4
        } else {
            0.6
        };
        let near = within_use_radius(&self.world, actor, target, radius)
            .map_err(|_| E::MissingGeometry)?;
        if near {
            self.exchange_reach(gift.parties)?;
            let (position, _) = self
                .world
                .actor_in_frame(target, cell)
                .map_err(|_| E::MissingGeometry)?;
            let delta = position - state.position();
            // WorldApproach produces turn-only control outside this cone.
            if delta.x.hypot(delta.y) < 0.01
                || bace_motion::heading_delta(state.heading_radians(), (-delta.x).atan2(delta.y))
                    .map_err(|_| E::MissingGeometry)?
                    .abs()
                    < 0.5
            {
                return Ok(true);
            }
        }
        gift.movement
            .advance(&mut self.world, actor, target, radius)
            .map_err(|_| E::StaleSnapshot)?;
        Ok(false)
    }
}

#[cfg(test)]
mod tests;

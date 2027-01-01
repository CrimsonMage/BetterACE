//! ACE Player_Inventory.cs:3238–3257 and 3460–3472. Retain the offer
//! through movement and submit the original house snapshot only on arrival.
use super::*;
use crate::{HousingEntry, HousingInteraction, NpcScriptIdentity};
use bace_gameplay_api::HousingRejection as E;
use bace_inventory::ItemPlace;

#[derive(Clone)]
pub(super) struct Walk {
    entry: Box<HousingEntry>,
    epoch: u16,
    identity: NpcScriptIdentity,
    incarnation: Option<u64>,
}

impl Walk {
    pub(super) fn in_range(&self, kernel: &Kernel, source: EntityId) -> Result<bool, NpcFailure> {
        let context = self.entry.context;
        let actor = context.actor;
        let HousingInteraction::GiveDeed { recipient, deed } = self.entry.interaction else {
            return Err(NpcFailure::Conflict);
        };
        if recipient != source
            || kernel
                .characters
                .entered_binding(actor)
                .is_none_or(|b| b.session != context.session || b.account != context.account)
            || kernel
                .world
                .body(actor)
                .map_err(|_| NpcFailure::Cancelled)?
                .accepted()
                .epoch()
                != self.epoch
            || kernel.world.is_in_portal_transit(actor)
            || kernel
                .world
                .combatant(actor)
                .is_none_or(|c| c.health() == 0)
            || kernel.world.actor_region_dormant(source)
            || kernel.npcs.admitted_identity(source) != Some(self.identity)
            || kernel.world.combatant(source).map(|c| c.incarnation()) != self.incarnation
            || kernel
                .world
                .combatant(source)
                .is_some_and(|c| c.health() == 0)
            || kernel.magic.busy(actor)
            || kernel.combat.active(actor)
            || kernel.recall_busy(actor)
            || kernel.characters.reserved(actor)
            || kernel.inventory.reserved(actor)
            || kernel.inventory.reserved(deed.item)
            || !kernel.inventory.owned(actor, deed.item)
            || kernel.inventory.item(deed.item).is_none_or(|item| {
                item.revision != deed.revision
                    || item.template != 9549
                    || item.stack != 1
                    || item.trade_reserved
                    || !matches!(item.place, ItemPlace::Contained { equipped: 0, .. })
            })
        {
            return Err(NpcFailure::Cancelled);
        }
        kernel
            .npcs
            .player_use_in_range(source, actor, &kernel.world)
    }
}

impl Kernel {
    pub(in crate::kernel) fn begin_deed_give(
        &mut self,
        entry: Box<HousingEntry>,
    ) -> Result<Option<Box<HousingEntry>>, E> {
        let context = entry.context;
        let HousingInteraction::GiveDeed { recipient, .. } = entry.interaction else {
            return Err(E::InvalidPayment);
        };
        self.characters
            .authorize(context, self.world.body(context.actor).is_ok())
            .map_err(|_| E::NotBound)?;
        if entry.registration.state.owner != Some(context.actor)
            || entry.registration.owner_account != Some(context.account.0)
        {
            return Err(E::NotOwner);
        }
        self.check_approach(context.actor, recipient)
            .map_err(|_| E::DurabilityPending)?;
        let walk = Walk {
            entry,
            epoch: self
                .world
                .body(context.actor)
                .map_err(|_| E::NotBound)?
                .accepted()
                .epoch(),
            identity: self
                .npcs
                .admitted_identity(recipient)
                .ok_or(E::OutOfRange)?,
            incarnation: self.world.combatant(recipient).map(|c| c.incarnation()),
        };
        if walk.in_range(self, recipient).map_err(|_| E::OutOfRange)? {
            return Ok(Some(walk.entry));
        }
        self.start_approach(context, recipient, Action::Deed(Box::new(walk)))
            .map_err(|_| E::OutOfRange)?;
        Ok(None)
    }

    pub(in crate::kernel) fn poll_deed_give(
        &mut self,
        context: ActionContext,
        recipient: EntityId,
        cancel: bool,
    ) -> Result<Option<Box<HousingEntry>>, E> {
        match self
            .poll_approach(context.actor, recipient, Poll::Deed(context), cancel)
            .map_err(|_| E::OutOfRange)?
        {
            Some(Action::Deed(walk)) => Ok(Some(walk.entry)),
            None => Ok(None),
            _ => Err(E::StaleView),
        }
    }
}

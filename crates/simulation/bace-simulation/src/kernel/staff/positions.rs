//! ACE 47edade3 AdminCommands.HandleSave / HandleHome and
//! DeveloperCommands.HandleTeleType use only the invoking player's positions.
use super::*;
use crate::{PortalServiceEffect as Effect, PortalServiceOrigin as Origin};
use bace_gameplay_api::staff::StaffPositionKind as Kind;
use bace_interactions::{PortalError, PortalLinkMutation, RecallError};

impl Kernel {
    pub(in crate::kernel) fn staff_position(
        &mut self,
        context: ActionContext,
        kind: Kind,
        slot: u16,
        expected_epoch: u16,
        sudo: bool,
    ) -> Result<(), StaffError> {
        let actor = context.actor;
        self.authorize_staff(context, if kind == Kind::TeleType { 4 } else { 2 }, sudo)?;
        if kind != Kind::TeleType && !matches!(slot, 4 | 17..=25) {
            return Err(StaffError::Invalid);
        }
        if self
            .world
            .actor_state(actor)
            .map_err(|_| StaffError::NotBound)?
            .1
            .epoch()
            != expected_epoch
        {
            return Err(StaffError::Stale);
        }
        if self.magic.busy(actor)
            || self.recall_busy(actor)
            || self.world.has_reserved_vitals(actor)
            || self.world.is_in_portal_transit(actor)
            || self.player_death_pending(actor)
            || self.world.combatant(actor).is_none_or(|c| c.health() == 0)
        {
            return Err(StaffError::Busy);
        }
        let origin = Origin::StaffPosition {
            issuer: context,
            kind,
            slot,
        };
        let links = self.portal_links(actor).ok_or(StaffError::MissingTarget)?;
        let accepted = || {
            self.accepted_portal_position(actor)
                .map_err(|_| StaffError::Invalid)
        };
        let effect = if kind == Kind::Save {
            let position = accepted()?;
            let before = links.position(slot);
            // A new Sanctuary also updates the native character service.
            // @save has no lifestone-use stamina charge. Repeating the same
            // save leaves the service unchanged and advances only the link.
            if slot == 4 && before != Some(position) {
                let stamina = self
                    .world
                    .vital(actor, bace_entity::EntityVital::Stamina)
                    .map_err(|_| StaffError::Invalid)?
                    .current;
                return self
                    .stage_sanctuary(actor, position, stamina, stamina, origin)
                    .map(|_| ())
                    .map_err(|e| match e {
                        RecallError::Busy | RecallError::Capacity => StaffError::Busy,
                        _ => StaffError::Invalid,
                    });
            }
            Effect::Link(PortalLinkMutation {
                before_revision: links.revision(),
                after_revision: links
                    .revision()
                    .checked_add(1)
                    .ok_or(StaffError::Overflow)?,
                position_slot: slot,
                before,
                after: position,
                data_id: None,
                tied_summoned: false,
            })
        } else {
            let target = if slot == 1 {
                accepted()?
            } else {
                links.position(slot).ok_or(StaffError::MissingTarget)?
            };
            Effect::Teleport(vec![
                self.portal_teleport(actor, target)
                    .map_err(|_| StaffError::Invalid)?,
            ])
        };
        self.stage_owned_portal_request(actor, expected_epoch, 0, origin, 0, effect, None)
            .map_err(|error| match error {
                PortalError::MissingAssets => StaffError::MissingGeometry,
                PortalError::Conflict | PortalError::Capacity | PortalError::Teleporting => {
                    StaffError::Busy
                }
                _ => StaffError::Invalid,
            })
    }
}

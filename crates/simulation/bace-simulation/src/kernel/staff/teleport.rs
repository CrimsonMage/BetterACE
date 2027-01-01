//! ACE AdminCommands.HandleTeleto, HandleTeleToMe, HandleTeleReturn.
//! The named player's live binding and pose are read again at admission.
use super::*;
use bace_gameplay_api::{social::SocialEvent, staff::StaffTeleportKind as Kind};
use bace_interactions::PortalError;

impl Kernel {
    pub(in crate::kernel) fn staff_player_teleport(
        &mut self,
        context: ActionContext,
        other: CharacterBinding,
        expected_epoch: u16,
        kind: Kind,
        sudo: bool,
    ) -> Result<(), StaffError> {
        self.authorize_staff(context, 2, sudo)?;
        if !self.characters.binding_matches(other)
            || self
                .staff
                .registration(other.actor)
                .is_none_or(|r| r.binding != other)
        {
            return Err(StaffError::MissingTarget);
        }
        if self
            .world
            .actor_state(context.actor)
            .map_err(|_| StaffError::NotBound)?
            .1
            .epoch()
            != expected_epoch
        {
            return Err(StaffError::Stale);
        }
        let current = |actor| {
            self.accepted_portal_position(actor)
                .map_err(|_| StaffError::MissingTarget)
        };
        let (actor, position, origin) = match kind {
            Kind::ToPlayer => (
                context.actor,
                current(other.actor)?,
                crate::PortalServiceOrigin::Staff(context),
            ),
            Kind::BringPlayer | Kind::ReturnPlayer => {
                let target = other.actor;
                let links = self.portal_links(target).ok_or(StaffError::MissingTarget)?;
                let (position, saved) = if kind == Kind::BringPlayer {
                    (current(context.actor)?, Some(current(target)?))
                } else {
                    (links.position(27).ok_or(StaffError::MissingTarget)?, None)
                };
                let mut candidate = links.clone();
                candidate
                    .set_staff_return(saved)
                    .map_err(|_| StaffError::Invalid)?;
                self.staff_move_notices(context, target, saved.is_none())?;
                (
                    target,
                    position,
                    crate::PortalServiceOrigin::StaffMove {
                        issuer: context,
                        target,
                        saved,
                    },
                )
            }
            Kind::Location => return Err(StaffError::Invalid),
        };
        if self.magic.busy(actor)
            || self.recall_busy(actor)
            || self.world.has_reserved_vitals(actor)
            || self.world.is_in_portal_transit(other.actor)
            || self.player_death_pending(actor)
        {
            return Err(StaffError::Busy);
        }
        let movement = self
            .portal_teleport(actor, position)
            .map_err(|_| StaffError::Invalid)?;
        // Fencing both participants keeps the issuer and subject bound until
        // the placement and any return point have one exact durable receipt.
        self.stage_owned_portal_request(
            context.actor,
            expected_epoch,
            0,
            origin,
            0,
            crate::PortalServiceEffect::Teleport(vec![movement]),
            None,
        )
        .map_err(|e| match e {
            PortalError::MissingAssets => StaffError::MissingGeometry,
            PortalError::Conflict | PortalError::Capacity | PortalError::Teleporting => {
                StaffError::Busy
            }
            _ => StaffError::Invalid,
        })
    }

    /// BetterACE also acknowledges authorized self travel. Keep these
    /// messages staged until the committed portal movement is applied.
    pub(in crate::kernel) fn staff_travel_notices(
        &self,
        issuer: ActionContext,
        movement: &bace_world::WorldTeleport,
        destination: Option<(bace_gameplay_api::staff::StaffPositionKind, u16)>,
    ) -> Result<(Vec<SocialEvent>, SocialEvent), StaffError> {
        if self.social.events.len().saturating_add(2) > self.social.capacity {
            return Err(StaffError::Capacity);
        }
        let name = &self
            .social
            .directory
            .presence(issuer.actor)
            .ok_or(StaffError::NotBound)?
            .identity
            .name;
        let p = movement.position;
        let location = format!(
            "0x{:08X} [{:.2}, {:.2}, {:.2}]",
            movement.destination.0, p.x, p.y, p.z
        );
        let audit =
            self.prepare_staff_audit(issuer, vec![format!("{name} teleported to {location}.")])?;
        use bace_gameplay_api::staff::StaffPositionKind;
        let text = match destination {
            Some((StaffPositionKind::Home, 4)) => "Recalling to Sanctuary".into(),
            Some((StaffPositionKind::Home, slot @ 17..=25)) => {
                format!("Recalling to Save{}", slot - 16)
            }
            Some((StaffPositionKind::TeleType, _)) => format!(
                "Location {:08X} [{} {} {}]",
                movement.destination.0, p.x, p.y, p.z
            ),
            _ => format!("Teleported to {location}."),
        };
        Ok((
            audit,
            SocialEvent::System {
                recipient: issuer.actor,
                text,
                chat_type: 0,
            },
        ))
    }

    pub(in crate::kernel) fn staff_move_notices(
        &self,
        issuer: ActionContext,
        target: EntityId,
        returning: bool,
    ) -> Result<(Vec<SocialEvent>, SocialEvent), StaffError> {
        if self.social.events.len().saturating_add(3) > self.social.capacity {
            return Err(StaffError::Capacity);
        }
        let name = |actor| {
            self.social
                .directory
                .presence(actor)
                .map(|p| p.identity.name.as_str())
                .ok_or(StaffError::MissingTarget)
        };
        let (sender, recipient) = (name(issuer.actor)?, name(target)?);
        let (audit, message) = if returning {
            (
                format!("{sender} has returned {recipient} to their previous location."),
                format!("{sender} has returned you to your previous location."),
            )
        } else {
            (
                format!("{sender} has teleported {recipient} to them."),
                format!("{sender} has teleported you."),
            )
        };
        Ok((
            self.prepare_staff_audit(issuer, vec![audit])?,
            SocialEvent::System {
                recipient: target,
                text: message,
                chat_type: 7,
            },
        ))
    }
}

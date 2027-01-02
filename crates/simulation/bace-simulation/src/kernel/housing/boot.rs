//! ACE House.OnProperty, House.BootAll and Player.HandleActionBoot.
//! Each target is independently staged through the normal durable portal path.
use super::*;
use crate::{HousingDecision, HousingRegistration, PortalServiceEffect, PortalServiceOrigin};
use bace_gameplay_api::HousingRejection as E;
use bace_interactions::PortalPosition;

fn property(home: PortalPosition, apartment: bool, cell: u32, x: f32, y: f32) -> bool {
    if apartment {
        return home.cell == cell;
    }
    // PositionExtensions.GetOutdoorCell projects indoor and outdoor local
    // coordinates onto an 8 x 8 grid of 24 metre cells in this landblock.
    let index = |v: f32| (0.0..192.).contains(&v).then_some(v as u32 / 24);
    home.cell >> 16 == cell >> 16
        && index(x).is_some()
        && index(y).is_some()
        && index(home.origin[0]) == index(x)
        && index(home.origin[1]) == index(y)
}

fn can_boot(owner: EntityId, issuer: ActionContext, guest: CharacterBinding) -> bool {
    guest.actor != owner && guest.actor != issuer.actor && guest.account != issuer.account
}

impl Kernel {
    pub(super) fn boot_house_guests(
        &mut self,
        context: ActionContext,
        registration: &HousingRegistration,
        guest: Option<EntityId>,
        home: PortalPosition,
        destination: Option<PortalPosition>,
        revoked: Option<&bace_housing::HousingProposal>,
    ) -> Result<HousingDecision, E> {
        let state = &registration.state;
        let owner = state.owner.ok_or(E::NotOwner)?;
        let delegated = revoked.is_some() && self.house_monarch(context) == Ok(owner);
        if (!delegated && registration.owner_account != Some(context.account.0))
            || self
                .characters
                .entered_binding(context.actor)
                .is_none_or(|binding| {
                    binding.account != context.account || binding.session != context.session
                })
        {
            return Err(E::NotOwner);
        }
        if self.housing.reserved(state.house)
            || !self.housing.matches_generation(
                state.house,
                state.generation,
                registration.owner_account,
            )
        {
            return Err(E::StaleView);
        }
        if (state.house.0 >> 12) & 0xffff != home.cell >> 16 {
            return Err(E::MissingHouse);
        }
        let offline = guest.is_some_and(|id| !self.characters.entered(id));
        let targets: Vec<_> = self
            .characters
            .actors()
            .filter(|id| guest.is_none_or(|g| g == *id))
            .filter_map(|id| self.characters.entered_binding(id))
            .filter(|b| {
                can_boot(owner, context, *b) && Some(b.account.0) != registration.owner_account
            })
            .filter_map(|b| {
                let (cell, pose) = self.world.actor_state(b.actor).ok()?;
                let p = pose.position();
                if !property(home, registration.rules.apartment, cell.0, p.x, p.y) {
                    return None;
                }
                if let Some(change) = revoked {
                    let monarch = self.allegiance_relation(b.actor).map(|a| a.monarch);
                    if !change.removes_visitor(b.actor, monarch) {
                        return None;
                    }
                }
                Some((b.actor, pose.epoch()))
            })
            .take(257)
            .collect();
        if targets.len() > 256 {
            return Err(E::Capacity);
        }
        let mut submitted = 0;
        let mut busy = 0;
        for (actor, epoch) in targets {
            if let Some(dest) = destination
                && dest.cell >> 16 == home.cell >> 16
                && let Ok(movement) = self.portal_teleport(actor, dest)
                && self
                    .stage_owned_portal_request(
                        actor,
                        epoch,
                        0,
                        PortalServiceOrigin::HouseBoot(context),
                        0,
                        PortalServiceEffect::Teleport(vec![movement]),
                        None,
                    )
                    .is_ok()
            {
                submitted += 1;
            } else {
                busy += 1;
            }
        }
        Ok(HousingDecision::Boot {
            submitted,
            busy,
            offline,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_gameplay_api::SessionId;
    use bace_types::AccountId;
    #[test]
    fn guest_boot_excludes_account_alts_and_unrelated_cells() {
        let home = PortalPosition {
            cell: 0x02000111,
            origin: [24., 47., 12.],
            rotation: [1., 0., 0., 0.],
        };
        assert!(property(home, false, 0x0200000a, 47.5, 24.));
        assert!(!property(home, false, 0x0200000b, 48., 24.));
        assert!(!property(home, false, 0x0201000a, 47.5, 24.));
        assert!(!property(home, true, 0x02000112, 24., 47.));
        assert!(property(home, true, home.cell, 25., 49.));
        let owner = EntityId(1);
        let issuer = ActionContext {
            actor: EntityId(2),
            session: SessionId(1),
            account: AccountId(10),
            sequence: 1,
        };
        let guest = CharacterBinding {
            actor: EntityId(3),
            session: SessionId(2),
            account: AccountId(11),
        };
        assert!(can_boot(owner, issuer, guest));
        assert!(!can_boot(
            owner,
            issuer,
            CharacterBinding {
                actor: owner,
                ..guest
            }
        ));
        assert!(!can_boot(
            owner,
            issuer,
            CharacterBinding {
                account: issuer.account,
                ..guest
            }
        ));
    }
}

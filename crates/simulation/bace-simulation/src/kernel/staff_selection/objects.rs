//! ACE 47edade3 Player.HandleActionIdentifyObject (Player.cs:254–302)
//! retains the requested object for successful non-creature appraisals too.
use super::*;
use crate::{CharacterRegistrationError as Error, ItemManaQueryOutcome, ItemManaQueryRequest};
use bace_gameplay_api::selection::AppraisedObject;

impl Kernel {
    pub(in crate::kernel) fn handle_identify(
        &mut self,
        context: ActionContext,
        target: EntityId,
        expected_player: Option<CharacterBinding>,
        item_owner: Option<CharacterBinding>,
        correlation: u64,
    ) {
        if item_owner.is_none()
            && (target.0 == 0
                || expected_player.is_some()
                || self.world.combatant(target).is_some())
        {
            self.handle_appraisal(context, target, expected_player, correlation);
            return;
        }
        let mut outcome = ItemManaQueryOutcome {
            correlation,
            result: Ok(None),
            assessment: None,
            item_revision: 0,
            shield: None,
            item: Default::default(),
            wielder: Default::default(),
        };
        let actor = context.actor;
        let binding = CharacterBinding {
            actor,
            session: context.session,
            account: context.account,
        };
        let selected = (|| {
            if correlation == 0
                || expected_player.is_some()
                || target.0 == 0
                || self.characters.entered_binding(actor) != Some(binding)
            {
                return Err(Error::OwnershipMismatch);
            }
            self.characters
                .authorize(context, self.world.body(actor).is_ok())
                .map_err(|_| Error::OwnershipMismatch)?;
            let stamp = if let Some(owner) = item_owner {
                let stamp = self
                    .carried_appraisal(actor, target, owner)
                    .ok_or(Error::OwnershipMismatch)?;
                outcome = self.answer_item_mana_query(ItemManaQueryRequest {
                    binding: owner,
                    target,
                    correlation,
                });
                outcome.result?;
                stamp
            } else {
                self.static_appraisal(actor, target)
                    .ok_or(Error::MissingActor)?
            };
            let selection = self
                .staff
                .selections
                .get_mut(&actor)
                .ok_or(Error::MissingActor)?;
            if selection.requested_appraisal != Some(target)
                || selection.requested_object != Some(stamp)
            {
                selection.appraisal_requested_at = self.tick as f64 / 30.;
            }
            selection.requested_appraisal = Some(target);
            selection.current_appraisal = Some(target);
            selection.requested_object = Some(stamp);
            selection.requested_body = None;
            selection.current_body = None;
            Ok(())
        })();
        if let Err(error) = selected {
            outcome.result = Err(error);
        }
        self.item_mana_query_outcomes.push_back(outcome);
    }

    // Player_Inventory.FindObject searches the examiner's bags and visible
    // wielded objects. Never extend this to another player's private bag.
    pub(in crate::kernel) fn carried_appraisal(
        &self,
        actor: EntityId,
        target: EntityId,
        owner: CharacterBinding,
    ) -> Option<AppraisedObject> {
        let item = self.inventory.item(target)?;
        if self.characters.entered_binding(owner.actor) != Some(owner)
            || !self.inventory.owned(owner.actor, target)
        {
            return None;
        }
        if actor != owner.actor
            && (!matches!(
                item.place,
                bace_inventory::ItemPlace::Contained { container, equipped, .. }
                    if container == owner.actor && equipped != 0
            ) || self.target_in_landblock_scope(actor, owner.actor) != Ok(true)
                || self.world.is_in_portal_transit(owner.actor))
        {
            return None;
        }
        Some(AppraisedObject::Carried {
            owner,
            template: item.template,
        })
    }

    pub(in crate::kernel) fn static_appraisal(
        &self,
        actor: EntityId,
        target: EntityId,
    ) -> Option<AppraisedObject> {
        if self.target_in_landblock_scope(actor, target) != Ok(true)
            || self.world.is_in_portal_transit(actor)
            || self.world.is_in_portal_transit(target)
            || self.world.combatant(target).is_some()
        {
            return None;
        }
        let (cell, _) = self.world.actor_state(target).ok()?;
        let block = (cell.0 >> 16) as u16;
        let region = self.region_residency.state(block)?;
        if !matches!(
            region.phase,
            crate::RegionPhase::Active | crate::RegionPhase::Dormant
        ) {
            return None;
        }
        let &(epoch, revision, _) = self.region_content_heads.get(&block)?;
        (epoch == region.epoch).then_some(AppraisedObject::Static {
            block,
            epoch,
            revision,
        })
    }
}

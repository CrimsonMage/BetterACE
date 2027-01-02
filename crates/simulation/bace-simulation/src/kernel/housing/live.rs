use super::*;
use crate::{
    HousingAction, HousingCommand, HousingCommandOutcome, HousingDecision, HousingEntry,
    HousingInteraction,
};
use bace_gameplay_api::{HousingRejection as E, HousingRequest};
use bace_housing::HousingActor;

impl Kernel {
    pub fn pop_housing_outcome(&mut self) -> Option<HousingCommandOutcome> {
        // Keep the original bounded output slot until the matching magic
        // terminal arrives. The general server-cast drain must never take it.
        let pending = self.housing_outcomes.front_mut()?;
        if let Ok(HousingDecision::HiddenHook {
            cast: slot @ Some(_),
            ..
        }) = &mut pending.result
        {
            let (hook, spell) = (*slot)?;
            let result = self
                .magic
                .take_emote_outcome(hook, pending.correlation)?
                .result;
            if matches!(result, Ok(bace_gameplay_api::CastChange::Started { .. })) {
                return None;
            }
            self.magic.release_emote_outcome(hook, pending.correlation);
            *slot = None;
            if !matches!(result, Ok(bace_gameplay_api::CastChange::Completed { .. })) {
                pending.result = Ok(HousingDecision::HiddenCastRejected {
                    spell,
                    stage: "completion",
                    cause: result
                        .err()
                        .unwrap_or(bace_gameplay_api::CastRejection::InvalidState),
                });
            }
        }
        // Both a rejected admission and a completed cast must give the
        // anchor back to the inventory owner. Release only temporary caster
        // metadata, retaining the item registry for normal region unload.
        if let Some((event, hook)) = self.housing.hook_caster
            && event == pending.correlation
        {
            self.magic.rollback_fresh_npc(hook).ok()?;
            self.housing.hook_caster = None;
        }
        self.housing_outcomes.pop_front()
    }

    pub(in crate::kernel) fn housing_command(
        &mut self,
        command: HousingCommand,
    ) -> HousingCommandOutcome {
        let result = match command.action {
            HousingAction::ResolveAllegiance(context) => self
                .house_monarch(context)
                .map(HousingDecision::AllegianceMonarch),
            HousingAction::Evict { house, generation } => {
                self.evict_house_access(house, generation);
                Ok(HousingDecision::Finished)
            }
            HousingAction::Enter(entry)
                if matches!(entry.interaction, HousingInteraction::GiveDeed { .. }) =>
            {
                self.begin_deed_give(entry)
                    .and_then(|entry| self.settle_deed_walk(entry))
            }
            HousingAction::PollDeed {
                context,
                recipient,
                cancel,
            } => self
                .poll_deed_give(context, recipient, cancel)
                .and_then(|entry| self.settle_deed_walk(entry)),
            HousingAction::Enter(entry)
                if matches!(entry.interaction, HousingInteraction::HiddenHook { .. }) =>
            {
                self.activate_hidden_hook(
                    entry.context,
                    &entry.registration,
                    entry.source_revision,
                    &entry.interaction,
                    command.correlation,
                )
            }
            HousingAction::Enter(entry) => self.enter_housing(*entry),
            HousingAction::Prepare { operation, grants } => {
                self.prepare_live_housing(operation, &grants)
            }
            HousingAction::Confirm {
                boot,
                actor_revision,
                household,
                inventory,
            } => self.finish_live_housing(
                household.operation,
                boot,
                (household, actor_revision),
                inventory,
            ),
            HousingAction::Reject {
                operation,
                inventory,
            } => self.reject_live_housing(operation, inventory),
        };
        HousingCommandOutcome {
            correlation: command.correlation,
            result,
        }
    }

    fn settle_deed_walk(&mut self, entry: Option<Box<HousingEntry>>) -> Result<HousingDecision, E> {
        match entry {
            None => Ok(HousingDecision::ApproachingDeed),
            Some(entry) => self.enter_housing(*entry),
        }
    }

    pub(super) fn house_monarch(&self, context: ActionContext) -> Result<EntityId, E> {
        let binding = self
            .characters
            .entered_binding(context.actor)
            .ok_or(E::NotBound)?;
        if binding.account != context.account || binding.session != context.session {
            return Err(E::NotBound);
        }
        let relation = self
            .allegiance_relation(context.actor)
            .ok_or(E::AccessDenied)?;
        // ACE.Entity/Enum/AllegiancePermissionLevel.cs, Castellan=3 and Monarch=4.
        if relation.officer_level < 3 {
            return Err(E::NotOwner);
        }
        Ok(relation.monarch)
    }

    fn enter_housing(&mut self, entry: HousingEntry) -> Result<HousingDecision, E> {
        let HousingEntry {
            context,
            registration,
            source_revision,
            interaction,
            account_age,
            previous_purchase,
            owns_house,
            now,
        } = entry;
        let house = registration.state.house;
        let slumlord = registration.slumlord;
        if let HousingInteraction::Container(container, close_only) = &interaction {
            return self
                .use_house_container(
                    context,
                    &registration,
                    source_revision,
                    *container,
                    *close_only,
                )
                .map(HousingDecision::Container);
        }
        let uses_slumlord = matches!(
            interaction,
            HousingInteraction::Profile
                | HousingInteraction::Change(
                    HousingRequest::Buy { .. } | HousingRequest::Rent { .. },
                    _
                )
        );
        if uses_slumlord {
            let block = ((slumlord.0 >> 12) & 0xffff) as u16;
            if self
                .region_content_heads
                .get(&block)
                .is_none_or(|(_, revision, _)| *revision != source_revision)
            {
                return Err(E::StaleView);
            }
            self.authorize_vendor_use(context, slumlord)
                .map_err(|_| E::OutOfRange)?;
        } else if !matches!(
            interaction,
            HousingInteraction::Due { .. } | HousingInteraction::GiveDeed { .. }
        ) {
            // A Give already consumed its sequence before movement.
            self.characters
                .authorize(context, self.world.body(context.actor).is_ok())
                .map_err(|_| E::NotBound)?;
        }
        if let HousingInteraction::Boot {
            guest,
            home,
            destination,
        } = interaction
        {
            return self.boot_house_guests(context, &registration, guest, home, destination, None);
        }
        if matches!(interaction, HousingInteraction::AllegianceQuery) {
            return (registration.state.owner == Some(self.house_monarch(context)?))
                .then_some(HousingDecision::Read)
                .ok_or(E::NotOwner);
        }
        let owns_this = registration.state.owner == Some(context.actor);
        if matches!(interaction, HousingInteraction::OwnerAllegianceQuery) {
            if !owns_this || registration.owner_account != Some(context.account.0) {
                return Err(E::NotOwner);
            }
            return self
                .allegiance_relation(context.actor)
                .map(|_| HousingDecision::Read)
                .ok_or(E::AccessDenied);
        }
        let interaction = if let HousingInteraction::GiveDeed { recipient, deed } = interaction {
            if !owns_this || registration.owner_account != Some(context.account.0) {
                return Err(E::NotOwner);
            }
            // Recheck the admitted player and live CreatureType after cold
            // house preparation. This gate never applies to an owner command.
            if self
                .social_presence(context.actor)
                .is_some_and(|p| p.olthoi)
                && !matches!(
                    self.world
                        .properties(recipient)
                        .and_then(|p| p.get(bace_entity::PropertyFamily::Int, 2)),
                    Some(bace_entity::PropertyValue::Int(1))
                )
            {
                return Err(E::AccessDenied);
            }
            if self.inventory.reserved(recipient)
                || !self
                    .npcs
                    .accepts_deed(context.actor, recipient, &self.world)
            {
                return Err(E::OutOfRange);
            }
            HousingInteraction::Change(HousingRequest::Abandon, vec![deed])
        } else {
            interaction
        };
        let rules = &registration.rules;
        let level = self
            .characters
            .native_services(context.actor)
            .ok_or(E::NotBound)?
            .level;
        let allegiance = self.allegiance_relation(context.actor);
        let monarch = allegiance.is_some_and(|a| a.monarch == context.actor);
        let allegiance_rank = allegiance.map_or(0, |a| a.rank);
        let requirements = level >= rules.minimum_level
            && (!rules.requires_monarch || monarch)
            && allegiance_rank >= rules.minimum_rank;
        let revision = self
            .characters
            .get(context.actor)
            .ok_or(E::NotBound)?
            .revision();
        if matches!(interaction, HousingInteraction::Profile) {
            return Ok(HousingDecision::Read);
        }
        if matches!(interaction, HousingInteraction::Query) {
            return (owns_this || registration.owner_account == Some(context.account.0))
                .then_some(HousingDecision::Read)
                .ok_or(E::NotOwner);
        }
        if revision == u64::MAX {
            return Err(E::Overflow);
        }
        self.register_housing(registration)?;
        let admitted = match interaction {
            HousingInteraction::Change(request, payments) => {
                let actor = HousingActor {
                    actor: context.actor,
                    account: context.account.0,
                    level,
                    monarch,
                    allegiance_rank,
                    account_age_seconds: account_age,
                    previous_purchase,
                    owns_house,
                    in_range: uses_slumlord,
                };
                self.propose_housing_inner(context, request, actor, &payments, now, false)
                    .map(Some)
            }
            HousingInteraction::Due { enabled } if owns_this => {
                self.propose_due_housing_rent(house, now, enabled, requirements)
            }
            _ => Err(E::NotOwner),
        };
        match admitted {
            Ok(Some(operation)) => {
                let ticket = self
                    .take_housing_proposal()
                    .filter(|ticket| ticket.operation == operation)
                    .expect("scoped live housing owns its proposal");
                let revision = self
                    .characters
                    .get(context.actor)
                    .expect("accepted housing participant")
                    .revision();
                Ok(HousingDecision::Reserved(Box::new(ticket), revision))
            }
            other => {
                self.housing.unregister(house)?;
                other.map(|_| HousingDecision::Read)
            }
        }
    }

    fn prepare_live_housing(
        &mut self,
        operation: u64,
        grants: &[bace_inventory::InventoryItem],
    ) -> Result<HousingDecision, E> {
        let ticket = self
            .housing
            .pending_ticket(operation)
            .ok_or(E::StaleView)?
            .clone();
        if !crate::housing_commands::grant_template_valid(&ticket, grants)
            || grants
                .iter()
                .any(|item| !self.available_generator_id(item.id))
        {
            return Err(E::InvalidPayment);
        }
        let binding = self
            .prepare_housing_checkout(&ticket, grants)
            .map_err(|_| E::InvalidPayment)?;
        let inventory = binding.inventory_operation();
        if self.inventory.claim(inventory).is_err() {
            self.reject_housing_payment(&binding)
                .map_err(|_| E::StaleView)?;
            self.housing.unregister(ticket.proposal.after.house)?;
            return Err(E::StaleView);
        }
        let inventory = self
            .inventory
            .pending_ticket(inventory)
            .expect("claimed housing inventory");
        Ok(HousingDecision::Prepared(Box::new((
            binding,
            inventory.clone(),
        ))))
    }

    fn reject_live_housing(
        &mut self,
        operation: u64,
        inventory: Option<crate::HousingPaymentBinding>,
    ) -> Result<HousingDecision, E> {
        let house = self
            .housing
            .pending_ticket(operation)
            .ok_or(E::StaleView)?
            .proposal
            .after
            .house;
        if let Some(binding) = inventory {
            self.reject_housing_payment(&binding)
                .map_err(|_| E::StaleView)?;
        } else {
            self.reject_housing(operation)?;
        }
        self.housing.unregister(house)?;
        Ok(HousingDecision::Finished)
    }

    fn finish_live_housing(
        &mut self,
        operation: u64,
        boot: Option<crate::HousingBootSite>,
        receipt: (crate::HousingReceipt, u64),
        inventory: Option<(crate::HousingPaymentBinding, crate::InventoryReceipt)>,
    ) -> Result<HousingDecision, E> {
        let (household, actor_revision) = receipt;
        let ticket = self.housing.pending_ticket(operation).ok_or(E::StaleView)?;
        let actor = ticket.actor;
        if self.characters.reserved(actor)
            || self
                .characters
                .get(actor)
                .is_none_or(|p| p.revision() != actor_revision)
        {
            return Err(E::StaleView);
        }
        let confirmed = if let Some((binding, inventory)) = inventory {
            self.confirm_housing_payment(&binding, household, &inventory)
                .map_err(|_| E::StaleView)?;
            None
        } else {
            Some(self.confirm_housing_committed(household)?)
        };
        self.characters
            .touch_auxiliary(actor)
            .map_err(|_| E::Overflow)?;
        self.invalidate_house_containers(household.house, household.generation);
        let registration = self.housing.unregister(household.house)?;
        if let Some(ticket) = confirmed
            && ticket.proposal.revoked_entry()
        {
            // This is already committed. A missing boot spot or full portal queue
            // must not turn the save into a failed or retryable transaction.
            let Some(site) = boot.filter(|site| {
                site.issuer.actor == ticket.actor && site.issuer.account.0 == ticket.actor_account
            }) else {
                return Ok(HousingDecision::AccessEnforcementFailed(E::StaleView));
            };
            return Ok(self
                .boot_house_guests(
                    site.issuer,
                    &registration,
                    None,
                    site.home,
                    site.destination,
                    Some(&ticket.proposal),
                )
                .unwrap_or_else(HousingDecision::AccessEnforcementFailed));
        }
        Ok(HousingDecision::Finished)
    }
}

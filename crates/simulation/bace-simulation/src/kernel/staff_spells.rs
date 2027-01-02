//! Receipt-gated spellbook and title registry changes.
use super::*;
use bace_gameplay_api::staff::{
    StaffError as E, StaffEvent, StaffSpellDefinition, StaffSpellTicket, StaffTitleTicket,
};
impl Kernel {
    pub fn register_staff_spell_definitions(
        &mut self,
        definitions: Vec<StaffSpellDefinition>,
    ) -> Result<(), E> {
        if definitions.len() > 8192 || !self.staff.spells.is_empty() {
            return Err(E::Capacity);
        }
        let mut values = std::collections::BTreeMap::new();
        for value in definitions {
            if value.spell == 0
                || value.spell > 65535
                || value.name.len() > 1024
                || value.enum_name.len() > 128
                || values.insert(value.spell, value).is_some()
            {
                return Err(E::Invalid);
            }
        }
        self.staff.spells = values;
        Ok(())
    }
    pub fn prepare_staff_spellbook(
        &mut self,
        context: ActionContext,
        operation: u64,
        spell: u32,
        learn: bool,
        sudo: bool,
    ) -> Result<StaffSpellTicket, E> {
        if operation == 0 {
            return Err(E::Invalid);
        }
        let definition = self.staff.spells.get(&spell).ok_or(E::Invalid)?.clone();
        self.reserve_staff_book(context, operation, sudo)?;
        let result =
            self.characters
                .prepare_staff_spell(context, operation, spell, definition.name, learn);
        let ticket = match result {
            Ok(ticket) => ticket,
            Err(error) => {
                self.release_staff_book(context, operation)?;
                return Err(error);
            }
        };
        self.staff.push(StaffEvent::SpellProposal(ticket.clone()));
        Ok(ticket)
    }
    pub fn confirm_staff_spellbook(&mut self, ticket: &StaffSpellTicket) -> Result<(), E> {
        if !self.staff.room(1) {
            return Err(E::Capacity);
        }
        self.characters.validate_staff_spell(ticket)?;
        self.release_staff_book(ticket.context, ticket.operation)?;
        self.characters.adopt_staff_spell(ticket)?;
        self.magic
            .staff_known_spell(ticket.context.actor, ticket.spell, ticket.learn);
        self.staff.push(StaffEvent::Spellbook {
            context: ticket.context,
            spell: ticket.spell,
            name: ticket.name.clone(),
            learn: ticket.learn,
            changed: ticket.before != ticket.after,
            revision: ticket.after_revision,
        });
        Ok(())
    }
    pub fn reject_staff_spellbook(&mut self, ticket: &StaffSpellTicket) -> Result<(), E> {
        self.characters.validate_staff_spell(ticket)?;
        self.release_staff_book(ticket.context, ticket.operation)?;
        self.characters.reject_staff_spell(ticket)
    }

    fn reserve_staff_book(
        &mut self,
        context: ActionContext,
        operation: u64,
        sudo: bool,
    ) -> Result<(), E> {
        self.authorize_staff(context, 4, sudo)?;
        self.reserve_book_registry(context, operation)
    }

    /// GameActionMagicRemoveSpellId and Player.HandleActionMagicRemoveSpellId.
    /// Authorize the Player operation separately. Only the existing removal
    /// transaction and registry reservation are shared with staff spell edits.
    pub(super) fn prepare_player_forget_spell(
        &mut self,
        context: ActionContext,
        operation: u64,
        spell: u16,
    ) -> Result<bool, E> {
        if operation == 0 || spell == 0 {
            return Err(E::Invalid);
        }
        self.authorize_staff(context, 0, false)?;
        let spell = u32::from(spell);
        if !self.characters.entered(context.actor) {
            return Err(E::NotBound);
        }
        if !self
            .characters
            .knows_spell(context.actor, spell)
            .ok_or(E::NotBound)?
        {
            return Ok(false);
        }
        self.reserve_book_registry(context, operation)?;
        match self
            .characters
            .prepare_staff_spell(context, operation, spell, String::new(), false)
        {
            Ok(ticket) => {
                self.staff.push(StaffEvent::SpellProposal(ticket));
                Ok(true)
            }
            Err(error) => {
                self.release_staff_book(context, operation)?;
                Err(error)
            }
        }
    }

    fn reserve_book_registry(&mut self, context: ActionContext, operation: u64) -> Result<(), E> {
        let actor = context.actor;
        let now = self.tick as f64 / 30.;
        if self.staff.spell_registries.contains_key(&operation)
            || self.magic.registry_reserved(actor)
        {
            return Err(E::Busy);
        }
        self.magic.prepare_registry_time(now).map_err(|_| E::Busy)?;
        self.sync_registry_revisions().map_err(|_| E::Overflow)?;
        let reserved = self.magic.registry(actor).is_some();
        if reserved {
            self.magic
                .reserve_registry(actor, true, now)
                .map_err(|_| E::Busy)?;
            self.staff.spell_registries.insert(operation, actor);
        }
        Ok(())
    }
    fn release_staff_book(&mut self, context: ActionContext, operation: u64) -> Result<(), E> {
        if let Some(&actor) = self.staff.spell_registries.get(&operation) {
            if actor != context.actor {
                return Err(E::Stale);
            }
            self.magic
                .reserve_registry(actor, false, self.tick as f64 / 30.)
                .map_err(|_| E::Busy)?;
            self.staff.spell_registries.remove(&operation);
        }
        Ok(())
    }
    pub(super) fn prepare_staff_titles(
        &mut self,
        context: ActionContext,
        operation: u64,
        title: Option<u32>,
        sudo: bool,
    ) -> Result<bool, E> {
        self.reserve_staff_book(context, operation, sudo)?;
        match self
            .characters
            .prepare_staff_titles(context, operation, title)
        {
            Ok(Some(ticket)) => {
                self.staff.push(StaffEvent::TitleProposal(ticket));
                Ok(true)
            }
            result => {
                self.release_staff_book(context, operation)?;
                result.map(|_| false)
            }
        }
    }
    pub(super) fn resolve_staff_titles(
        &mut self,
        ticket: &StaffTitleTicket,
        committed: bool,
    ) -> Result<(), E> {
        self.characters.validate_staff_titles(ticket)?;
        self.release_staff_book(ticket.context, ticket.operation)?;
        self.characters.resolve_staff_titles(ticket, committed)?;
        if committed { Ok(()) } else { Err(E::Stale) }
    }
}
#[cfg(test)]
mod titles;

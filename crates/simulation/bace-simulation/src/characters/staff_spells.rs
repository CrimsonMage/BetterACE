//! Staff spellbook writes reserve the same character aggregate as skill/XP work.
use super::*;
use bace_gameplay_api::staff::{
    StaffBookTicket, StaffError as E, StaffSpellTicket, StaffTitleTicket,
};
impl Characters {
    pub(crate) fn prepare_staff_spell(
        &mut self,
        context: ActionContext,
        operation: u64,
        spell: u32,
        name: String,
        learn: bool,
    ) -> Result<StaffSpellTicket, E> {
        if self.reserved(context.actor) {
            return Err(E::Busy);
        }
        let entry = self.entries.get_mut(&context.actor).ok_or(E::NotBound)?;
        let before = entry.ui.as_ref().ok_or(E::Invalid)?.known_spells.clone();
        let mut after = before.clone();
        if learn {
            if !after.contains(&spell) {
                if after.len() >= 4096 {
                    return Err(E::Capacity);
                }
                after.push(spell);
            }
        } else {
            after.retain(|id| *id != spell);
        }
        let before_revision = entry.progression.revision();
        let after_revision = if before == after {
            before_revision
        } else {
            before_revision.checked_add(1).ok_or(E::Overflow)?
        };
        let ticket = StaffSpellTicket {
            operation,
            context,
            spell,
            name,
            learn,
            before_revision,
            after_revision,
            before,
            after,
        };
        entry.staff_book = Some(StaffBookTicket::Spell(ticket.clone()));
        Ok(ticket)
    }
    pub(crate) fn validate_staff_spell(&self, ticket: &StaffSpellTicket) -> Result<(), E> {
        let entry = self.entries.get(&ticket.context.actor).ok_or(E::NotBound)?;
        if !matches!(&entry.staff_book, Some(StaffBookTicket::Spell(t)) if t == ticket)
            || entry.progression.revision() != ticket.before_revision
            || entry
                .ui
                .as_ref()
                .is_none_or(|ui| ui.known_spells != ticket.before)
        {
            return Err(E::Stale);
        }
        Ok(())
    }
    pub(crate) fn adopt_staff_spell(&mut self, ticket: &StaffSpellTicket) -> Result<(), E> {
        self.validate_staff_spell(ticket)?;
        let entry = self
            .entries
            .get_mut(&ticket.context.actor)
            .ok_or(E::NotBound)?;
        if ticket.before_revision != ticket.after_revision {
            entry
                .progression
                .touch_revision()
                .map_err(|_| E::Overflow)?;
        }
        entry.ui.as_mut().ok_or(E::Invalid)?.known_spells = ticket.after.clone();
        entry.staff_book = None;
        Ok(())
    }
    pub(crate) fn reject_staff_spell(&mut self, ticket: &StaffSpellTicket) -> Result<(), E> {
        self.validate_staff_spell(ticket)?;
        self.entries
            .get_mut(&ticket.context.actor)
            .ok_or(E::NotBound)?
            .staff_book = None;
        Ok(())
    }

    pub(crate) fn prepare_staff_titles(
        &mut self,
        context: ActionContext,
        operation: u64,
        title: Option<u32>,
    ) -> Result<Option<StaffTitleTicket>, E> {
        if self.reserved(context.actor) {
            return Err(E::Busy);
        }
        let entry = self.entries.get_mut(&context.actor).ok_or(E::NotBound)?;
        let state = entry.native_services.as_ref().ok_or(E::NotBound)?;
        let change = state
            .propose_titles(entry.progression.revision(), title)
            .map_err(|_| E::Invalid)?;
        if change.before_revision == change.after_revision {
            return Ok(None);
        }
        let ticket = StaffTitleTicket {
            context,
            operation,
            title,
            before: change.before.titles,
            after: change.after.titles,
            before_revision: change.before_revision,
            after_revision: change.after_revision,
        };
        entry.staff_book = Some(StaffBookTicket::Titles(ticket.clone()));
        Ok(Some(ticket))
    }

    pub(crate) fn validate_staff_titles(&self, ticket: &StaffTitleTicket) -> Result<(), E> {
        let entry = self.entries.get(&ticket.context.actor).ok_or(E::NotBound)?;
        if !matches!(&entry.staff_book,Some(StaffBookTicket::Titles(t)) if t == ticket)
            || entry.progression.revision() != ticket.before_revision
            || entry
                .native_services
                .as_ref()
                .is_none_or(|s| s.titles != ticket.before)
        {
            return Err(E::Stale);
        }
        Ok(())
    }

    pub(crate) fn resolve_staff_titles(
        &mut self,
        ticket: &StaffTitleTicket,
        committed: bool,
    ) -> Result<(), E> {
        self.validate_staff_titles(ticket)?;
        let entry = self
            .entries
            .get_mut(&ticket.context.actor)
            .ok_or(E::NotBound)?;
        if committed {
            let services = entry.native_services.as_mut().ok_or(E::NotBound)?;
            entry
                .progression
                .touch_revision()
                .map_err(|_| E::Overflow)?;
            services.titles.clone_from(&ticket.after);
        }
        entry.staff_book = None;
        Ok(())
    }
}

impl Characters {
    /// The consumable ticket already holds and advances the character revision.
    pub(crate) fn check_scroll_book(
        &self,
        actor: EntityId,
        spell: u16,
    ) -> Result<(), crate::HealingKitError> {
        use crate::HealingKitError as H;
        let book = &self
            .entries
            .get(&actor)
            .and_then(|entry| entry.ui.as_ref())
            .ok_or(H::Ownership)?
            .known_spells;
        if spell == 0 {
            Err(H::Content)
        } else if book.contains(&u32::from(spell)) {
            Err(H::AlreadyKnown)
        } else if book.len() >= 4096 {
            Err(H::Capacity)
        } else {
            Ok(())
        }
    }

    pub(crate) fn adopt_scroll_spell(&mut self, actor: EntityId, spell: u16) {
        self.entries
            .get_mut(&actor)
            .and_then(|entry| entry.ui.as_mut())
            .expect("preflighted reserved scroll book")
            .known_spells
            .push(u32::from(spell));
    }
}

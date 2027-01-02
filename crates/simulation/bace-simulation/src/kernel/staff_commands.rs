//! Typed staff ingress. Runtime queue admission is not execution acknowledgment.
use super::*;
mod player;
use bace_gameplay_api::staff::{StaffAction as A, StaffCommand, StaffError, StaffEvent};
impl Kernel {
    pub fn apply_staff_command(&mut self, command: StaffCommand) -> Result<(), Box<StaffCommand>> {
        if matches!(&command.action, A::QueryTarget { .. }) {
            self.drain_health_observations();
        }
        // One action projection plus one correlated outcome. Keep the original
        // command queued when output pressure prevents complete publication.
        let needed = match &command.action {
            A::Register(_) | A::Remove(_) => 1,
            A::Refresh(next) if !self.staff.revokes_house_bypass(*next) => 1,
            _ => 2,
        };
        if !self.staff.room(needed.min(self.staff.capacity())) {
            return Err(Box::new(command));
        }
        if matches!(&command.action, A::GagCommitted(_)) && !self.gag_commit_room() {
            return Err(Box::new(command));
        }
        if matches!(&command.action, A::GagRejected(_))
            && self.social.events.len() >= self.social.capacity
        {
            return Err(Box::new(command));
        }
        if let A::Audit { texts, .. } = &command.action
            && self.social.events.len().saturating_add(texts.len()) > self.social.capacity
        {
            return Err(Box::new(command));
        }
        if let A::Gag { target, .. } = &command.action
            && self
                .social_gags
                .states
                .get(&target.character)
                .is_some_and(|s| s.pending_interval.is_some())
        {
            return Err(Box::new(command));
        }
        if let A::PlayerKiller { mode, .. } = &command.action
            && !matches!(
                mode,
                bace_gameplay_api::staff::StaffPkMode::Inspect
                    | bace_gameplay_api::staff::StaffPkMode::UpdateTimer
            )
            && (self.social.events.len() >= self.social.capacity
                || self.player_deaths.events.len() >= self.player_deaths.capacity)
        {
            return Err(Box::new(command));
        }
        let actor = match &command.action {
            A::Gag { context, .. } | A::QueryTarget { context, .. } => Some(context.actor),
            A::GagCommitted(p) | A::GagRejected(p) => Some(p.context.actor),
            A::Register(r) | A::Refresh(r) => Some(r.binding.actor),
            A::Remove(b) => Some(b.actor),
            A::SpellCommitted(ticket) | A::SpellRejected(ticket) => Some(ticket.context.actor),
            A::TitlesResolved { ticket, .. } => Some(ticket.context.actor),
            A::AddTitles { context, .. }
            | A::ForgetSpell { context, .. }
            | A::Spellbook { context, .. }
            | A::Buff { context, .. } => Some(context.actor),
            A::Player { context, .. }
            | A::PlayerKiller { context, .. }
            | A::Broadcast { context, .. }
            | A::Audit { context, .. }
            | A::Regenerate { context, .. }
            | A::GrantExperience { context, .. }
            | A::GrantLuminance { context, .. }
            | A::MapTeleport { context, .. }
            | A::Position { context, .. }
            | A::PlayerTeleport { context, .. }
            | A::Teleport { context, .. }
            | A::Barber { context, .. }
            | A::Inspect { context, .. }
            | A::ToggleHouseBarriers { context, .. }
            | A::Run { context, .. }
            | A::CastSpell { context, .. }
            | A::Heal { context, .. } => Some(context.actor),
        };
        let mut proposal = matches!(
            &command.action,
            A::Spellbook { .. }
                | A::GrantExperience { .. }
                | A::GrantLuminance { .. }
                | A::Gag { .. }
        );
        let result = if needed > self.staff.capacity() {
            Err(StaffError::Capacity)
        } else if command.token == 0 {
            Err(StaffError::Invalid)
        } else {
            match command.action {
                A::Player { context, command } => self.player_command(context, command),
                A::QueryTarget {
                    context,
                    kind,
                    target,
                    mana,
                } => self.query_staff_target(context, kind, target, mana),
                A::Gag {
                    context,
                    target,
                    requested_name,
                    enabled,
                    unix_seconds,
                    sudo,
                } => self.prepare_staff_gag(
                    context,
                    command.token,
                    target,
                    requested_name,
                    enabled,
                    unix_seconds,
                    sudo,
                ),
                A::GagCommitted(p) => {
                    if p.operation == command.token {
                        self.complete_staff_gag(&p, true)
                    } else {
                        Err(StaffError::Invalid)
                    }
                }
                A::GagRejected(p) => {
                    if p.operation == command.token {
                        self.complete_staff_gag(&p, false)
                            .and(Err(StaffError::Stale))
                    } else {
                        Err(StaffError::Invalid)
                    }
                }
                A::Regenerate {
                    context,
                    target,
                    sudo,
                } => self.staff_regenerate(context, target, sudo),
                A::Broadcast {
                    context,
                    text,
                    emote,
                    local,
                    sudo,
                } => self.staff_broadcast(context, command.token, text, emote, local, sudo),
                A::Audit {
                    context,
                    texts,
                    sudo,
                } => self.staff_audit(context, texts, sudo),
                A::GrantExperience {
                    context,
                    target,
                    amount,
                    sudo,
                } => self.staff_grant_experience(context, target, amount, command.token, sudo),
                A::GrantLuminance {
                    context,
                    target,
                    amount,
                    sudo,
                } => self.staff_grant_luminance(context, target, amount, command.token, sudo),
                A::Buff {
                    context,
                    target,
                    fellowship,
                    maximum_level,
                    sudo,
                } => self.staff_buff(context, target, fellowship, maximum_level, sudo),
                A::CastSpell {
                    context,
                    target,
                    spell,
                    sudo,
                } => self.staff_cast_spell(context, target, spell, command.token, sudo),
                A::PlayerKiller {
                    context,
                    mode,
                    sudo,
                } => self.staff_pk(context, mode, sudo),
                A::ToggleHouseBarriers { context, sudo } => {
                    self.toggle_house_barriers(context, sudo)
                }
                A::Run {
                    context,
                    mode,
                    sudo,
                } => self.staff_run(context, mode, sudo),
                A::AddTitles {
                    context,
                    title,
                    sudo,
                } => self
                    .prepare_staff_titles(context, command.token, title, sudo)
                    .map(|pending| proposal = pending),
                A::TitlesResolved { ticket, committed } => {
                    if ticket.operation != command.token {
                        Err(StaffError::Invalid)
                    } else {
                        self.resolve_staff_titles(&ticket, committed)
                    }
                }
                A::ForgetSpell { context, spell } => self
                    .prepare_player_forget_spell(context, command.token, spell)
                    .map(|pending| proposal = pending),
                A::Spellbook {
                    context,
                    spell,
                    learn,
                    sudo,
                } => self
                    .prepare_staff_spellbook(context, command.token, spell, learn, sudo)
                    .map(|_| ()),
                A::SpellCommitted(ticket) => {
                    if ticket.operation == command.token {
                        self.confirm_staff_spellbook(&ticket)
                    } else {
                        Err(StaffError::Invalid)
                    }
                }
                A::SpellRejected(ticket) => {
                    if ticket.operation == command.token {
                        self.reject_staff_spellbook(&ticket)
                            .and(Err(StaffError::Stale))
                    } else {
                        Err(StaffError::Invalid)
                    }
                }
                A::Register(r) => self.register_staff(r),
                A::Refresh(r) => self.refresh_staff(r),
                A::Remove(b) => self.remove_staff(b),
                A::MapTeleport {
                    context,
                    request,
                    prepared,
                } => self.staff_map_teleport(context, request, prepared),
                A::Position {
                    context,
                    kind,
                    slot,
                    expected_epoch,
                    sudo,
                } => self.staff_position(context, kind, slot, expected_epoch, sudo),
                A::PlayerTeleport {
                    context,
                    other,
                    expected_epoch,
                    kind,
                    sudo,
                } => self.staff_player_teleport(context, other, expected_epoch, kind, sudo),
                A::Teleport {
                    context,
                    target,
                    destination,
                    expected_epoch,
                    kind,
                    sudo,
                } => self.staff_teleport(context, target, destination, expected_epoch, kind, sudo),
                A::Barber { context, sudo } => self.authorize_staff(context, 4, sudo),
                A::Inspect {
                    context,
                    target,
                    kind,
                    sudo,
                } => self.staff_inspect(context, target, kind, sudo),
                A::Heal {
                    context,
                    target,
                    target_name,
                    sudo,
                } => self.staff_heal(context, target, target_name.as_deref(), sudo),
            }
        };
        if proposal && result.is_ok() {
            return Ok(());
        }
        self.staff.push(StaffEvent::Outcome {
            token: command.token,
            actor,
            result,
        });
        Ok(())
    }
}

//! Pinned ACE AdminCommands.HandlePk and DeveloperCommands.HandlePKTimer.
//! The death owner also owns the persistent level and ordered status notices.
use super::*;
use bace_gameplay_api::staff::{StaffError, StaffEvent, StaffPkMode as Mode};

impl Kernel {
    pub(in crate::kernel) fn staff_pk(
        &mut self,
        context: ActionContext,
        mode: Mode,
        sudo: bool,
    ) -> Result<(), StaffError> {
        self.authorize_staff(context, 4, sudo)?;
        let actor = context.actor;
        let binding = self
            .characters
            .entered_binding(actor)
            .ok_or(StaffError::NotBound)?;
        if !self
            .world
            .combatant(actor)
            .is_some_and(|c| c.profile().player)
        {
            return Err(StaffError::NotBound);
        }
        let state = self
            .player_deaths
            .states
            .get(&actor)
            .ok_or(StaffError::NotBound)?;
        let (status, level, name) = match mode {
            Mode::Inspect => {
                let status = match state.pk_status {
                    0 => "Undef",
                    1 => "Protected",
                    2 => "NPK",
                    4 => "PK",
                    8 => "Unprotected",
                    16 => "RubberGlue",
                    32 => "Free",
                    64 => "PKLite",
                    _ => return Err(StaffError::Invalid),
                };
                self.staff.push(StaffEvent::Inspection {
                    context,
                    target: actor,
                    lines: vec![format!(
                        "Your current PK state is: {status}\nYou can change it to the following:\nNPK      = Non-Player Killer\nPK       = Player Killer\nPKL      = Player Killer Lite\nFree     = Can kill anything\n"
                    )],
                });
                return Ok(());
            }
            Mode::UpdateTimer => {
                crate::pk_activity::record_actor(&mut self.world, actor, self.tick as f64 / 30.);
                self.staff.push(StaffEvent::Inspection {
                    context,
                    target: actor,
                    lines: vec!["Updated PK timer".into()],
                });
                return Ok(());
            }
            Mode::Npk => (2, 0, "NPK"),
            Mode::Pk => (4, 1, "PK"),
            // @pk pkl intentionally sets temporary PKLite with an NPK level.
            Mode::PkLite => (64, 0, "PKLite"),
            Mode::Free => (32, 3, "Free"),
        };
        if self.player_deaths.reserved(actor) {
            return Err(StaffError::Busy);
        }
        let sender = &self
            .social
            .directory
            .presence(actor)
            .ok_or(StaffError::NotBound)?
            .identity
            .name;
        let audit = self.prepare_staff_audit(
            context,
            vec![format!("{sender} changed their PK state to {name}.")],
        )?;
        if (state.pk_status, state.pk_level) != (status, level) {
            if !self
                .characters
                .touch_auxiliary(actor)
                .map_err(|_| StaffError::Overflow)?
            {
                return Err(StaffError::Busy);
            }
            let state = self
                .player_deaths
                .states
                .get_mut(&actor)
                .expect("checked death state");
            state.pk_status = status;
            state.pk_level = level;
            self.synchronize_death_projection(actor);
        }
        self.player_deaths
            .events
            .push_back(crate::PlayerDeathEvent::PkStatus {
                actor,
                status,
                origin: crate::PkStatusOrigin::Staff(name),
                recipient: Some(binding),
            });
        self.publish_staff_audit(audit);
        Ok(())
    }
}

#[cfg(test)]
mod tests;

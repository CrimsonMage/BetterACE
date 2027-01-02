use super::*;
use bace_gameplay_api::{ActionContext, UiRequest, social::SocialEvent, staff::PlayerCommand};

impl Kernel {
    pub(super) fn player_command(
        &mut self,
        context: ActionContext,
        command: PlayerCommand,
    ) -> Result<(), StaffError> {
        let actor = context.actor;
        // apply_ui consumes the sequence itself. Other actions use the
        // ordinary live staff gate with the source Player minimum.
        if matches!(command, PlayerCommand::Configure { .. }) {
            self.staff.authorize(context)?;
        } else {
            self.authorize_staff(context, 0, false)?;
        }
        let now = self.tick as f64 / 30.;
        let lines = match command {
            PlayerCommand::Quests => {
                let rows = self
                    .npcs
                    .ceremony_quests(actor)
                    .ok_or(StaffError::MissingTarget)?
                    .iter()
                    .map(|(name, state)| {
                        (
                            name.to_owned(),
                            state.completions,
                            state.last_completed_seconds,
                        )
                    })
                    .collect();
                self.staff.push(StaffEvent::QuestLog { context, rows });
                return Ok(());
            }
            PlayerCommand::DebugCast => self.magic.cast_diagnostics(actor, now, &self.world),
            PlayerCommand::FixCast => {
                if self.social.events.len() == self.social.capacity {
                    return Err(StaffError::Capacity);
                }
                if self
                    .magic
                    .fix_cast(context, &mut self.world, now)
                    .map_err(|_| StaffError::Busy)?
                {
                    self.social.events.push_back(SocialEvent::Transient {
                        recipient: actor,
                        text: "Fixed casting state".into(),
                    });
                }
                return Ok(());
            }
            PlayerCommand::CastMeter(requested) => {
                let enabled = self.magic.set_cast_meter(actor, requested);
                vec![format!(
                    "Cast efficiency meter {}",
                    if enabled { "enabled" } else { "disabled" }
                )]
            }
            PlayerCommand::Configure {
                name,
                group,
                mask,
                enabled,
            } => {
                if name.len() > 64 || !name.bytes().all(|c| c.is_ascii_alphanumeric()) {
                    return Err(StaffError::Invalid);
                }
                let state = self.character_ui(actor).ok_or(StaffError::NotBound)?;
                let options = if group == 1 {
                    state.options1
                } else {
                    state.options2
                };
                let enabled = enabled.unwrap_or(options & mask == 0);
                self.apply_ui(
                    context,
                    UiRequest::SingleOption {
                        group,
                        mask,
                        enabled,
                    },
                )
                .map_err(|_| StaffError::Invalid)?;
                self.staff.push(StaffEvent::PlayerOption {
                    context,
                    text: format!(
                        "Character option {name} is now {}.",
                        if enabled { "on" } else { "off" }
                    ),
                    changed: (options & mask != 0) != enabled,
                });
                return Ok(());
            }
        };
        self.staff.push(StaffEvent::Inspection {
            context,
            target: actor,
            lines,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests;

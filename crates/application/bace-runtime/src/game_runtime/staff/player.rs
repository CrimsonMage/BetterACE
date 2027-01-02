//! Authenticated self-service commands from ACE PlayerCommands and
//! DeveloperCommands.HandleFixBusy at the pin in docs/baselines.toml.
use super::*;
use bace_gameplay_api::{
    social::SocialEvent,
    staff::{PlayerCommand, StaffAction},
};
use bace_replication::BatchLimits;
mod options;
mod reports;
#[cfg(test)]
mod tests;

pub(super) fn handles(name: &str) -> bool {
    matches!(
        name,
        "pop"
            | "fixbusy"
            | "objsend"
            | "fixcast"
            | "debugcast"
            | "castmeter"
            | "aceversion"
            | "myquests"
            | "reportbug"
            | "config"
            | "house-select"
    )
}

fn grouped(n: usize) -> String {
    if n < 1000 {
        n.to_string()
    } else {
        format!("{},{:03}", grouped(n / 1000), n % 1000)
    }
}

impl GameRuntime {
    /// Match the online-session roster, excluding loading, expired and
    /// duplicate bindings. No names or account identifiers leave the server.
    fn population(&mut self) -> usize {
        self.sessions
            .iter()
            .filter(|(key, session)| {
                let Some(player) = &session.loading else {
                    return false;
                };
                let binding = player.loaded.binding;
                session.connected
                    && !session.disconnected
                    && !session.terminated
                    && matches!(player.phase, lifecycle::Phase::Entered)
                    && session.account.id == binding.account
                    && binding.session.0 == key.generation
                    && self.players.entered(binding.actor)
                    && self
                        .players
                        .replication(binding.actor)
                        .is_some_and(|r| r.key == **key && r.binding == binding)
            })
            .count()
    }

    pub(super) fn player_command(
        &mut self,
        pending: &Pending,
        snapshot: &bace_simulation::PlayerReadSnapshot,
        command: &bace_admin::AuthorizedCommand,
    ) -> Result<Option<Phase>, String> {
        let key = pending.key;
        let context = pending.context;
        let actor = context.actor;
        let name = command.spec.name;
        if command.spec.access != bace_auth::AccessLevel::Player
            || self.sessions.get(&key).is_none_or(|s| {
                !s.connected || s.disconnected || s.terminated || s.account.id != context.account
            })
            || !self.players.entered(actor)
            || self
                .players
                .replication(actor)
                .is_none_or(|r| r.key != key || r.binding != snapshot.binding())
        {
            return Ok(None);
        }
        let policy = self.bootstrap.config.player_commands;
        let enabled = match name {
            "config" => policy.player_config_command,
            "myquests" => policy.quest_info_enabled,
            "aceversion" => policy.version_info_enabled,
            "reportbug" => policy.reportbug_enabled,
            _ => true,
        };
        let notice = |text| Ok(Some(Phase::Notice(text)));
        if !enabled {
            return notice(format!(
                "The command \"{name}\" is not currently enabled on this server."
            ));
        }
        let args = &command.arguments;
        let first = args.first().map(String::as_str);
        let limits = BatchLimits {
            max_messages: 16,
            max_bytes: self.limits.message_bytes,
            max_message_bytes: self.limits.message_bytes,
            max_string_bytes: 4096,
        };
        let submit = |command| {
            Ok(Some(Phase::Command(Box::new(StaffCommand {
                token: pending.token,
                action: StaffAction::Player { context, command },
            }))))
        };
        let event = match name {
            "pop" => {
                return notice(format!(
                    "Current world population: {}",
                    grouped(self.population())
                ));
            }
            "house-select" => {
                // HandleHouseSelect has no effect for single-house owners.
                // BetterACE cannot admit ACE legacy multi-house migrations.
                return notice("House selection requires multiple legacy houses.".to_owned());
            }
            "castmeter" => {
                return submit(PlayerCommand::CastMeter(
                    first.map(|s| s.eq_ignore_ascii_case("on")),
                ));
            }
            "fixcast" => return submit(PlayerCommand::FixCast),
            "debugcast" => return submit(PlayerCommand::DebugCast),
            "myquests" => return submit(PlayerCommand::Quests),
            "config" => {
                let Some(option) = first else {
                    return Ok(None);
                };
                if option.eq_ignore_ascii_case("list") {
                    self.player_text(context, bace_admin::player_options::list(), limits)?;
                    return Ok(None);
                }
                let Some(setting) = bace_admin::player_options::lookup(option) else {
                    return notice(format!(
                        "Unknown character option: {}",
                        option.chars().take(128).collect::<String>()
                    ));
                };
                let enabled = args.get(1).and_then(|value| {
                    if value.eq_ignore_ascii_case("on") {
                        Some(true)
                    } else if value.eq_ignore_ascii_case("off") {
                        Some(false)
                    } else {
                        None
                    }
                });
                return submit(PlayerCommand::Configure {
                    name: option.to_string(),
                    group: setting.group,
                    mask: setting.mask,
                    enabled,
                });
            }
            "objsend" => {
                let recent = self.staff.last_resend.get(&key).is_some_and(|last| {
                    self.last_elapsed.saturating_sub(*last) < Duration::from_secs(300)
                });
                if !recent {
                    let creatures =
                        first.is_some_and(|s| s.to_ascii_lowercase().contains("creature"));
                    if !self.visibility.service.request_object_resend(
                        key,
                        snapshot.binding(),
                        creatures,
                    ) {
                        return notice("Object visibility is not ready.".into());
                    }
                    self.staff.last_resend.insert(key, self.last_elapsed);
                    return Ok(None);
                }
                Some(SocialEvent::Transient {
                    recipient: actor,
                    text: "You have used this command too recently!".into(),
                })
            }
            "aceversion" => Some(SocialEvent::System {
                recipient: actor,
                chat_type: 20,
                text: format!("BetterACE {}", env!("CARGO_PKG_VERSION")),
            }),
            "reportbug" => {
                let Some(text) = self.report_url(key, snapshot, args) else {
                    return notice("Please use a shorter bug description.".into());
                };
                Some(SocialEvent::System {
                    recipient: actor,
                    chat_type: 31,
                    text,
                })
            }
            "fixbusy" => None,
            _ => return Err("unknown player command".into()),
        };
        let r = self
            .players
            .replication(actor)
            .ok_or("player command recipient missing")?;
        let batch = match event {
            Some(event) => {
                r.events
                    .project_social_event(r.binding, &event, &mut r.properties, limits)
            }
            None => r.events.project_cast_done(r.binding, 0, limits),
        }
        .map_err(|e| format!("private player command output: {e:?}"))?;
        self.staff.output.push_back(
            crate::game_messages::session_batch_command(key, batch).map_err(|e| e.to_string())?,
        );
        Ok(None)
    }

    pub(super) fn player_text(
        &mut self,
        context: ActionContext,
        lines: Vec<String>,
        limits: BatchLimits,
    ) -> Result<(), String> {
        let Some(r) = self.players.replication(context.actor).filter(|r| {
            r.binding.account == context.account && r.binding.session == context.session
        }) else {
            return Ok(());
        };
        // Network ordered batches accept at most 256 messages. Prepare every
        // chunk first so retrying a projection error cannot duplicate a prefix.
        let mut commands = Vec::new();
        let mut messages = Vec::new();
        let mut bytes: usize = 0;
        let batch = |messages| {
            crate::game_messages::session_batch_command(
                r.key,
                bace_replication::SessionBatch {
                    binding: r.binding,
                    messages,
                },
            )
            .map_err(|e| e.to_string())
        };
        for line in lines {
            let Ok(encoded) = bace_replication::project_staff_response(r.binding, &line, 0, limits)
            else {
                // An oversized or unencodable authored quest message must not
                // block every other session in the shared staff retry lane.
                let notice = bace_replication::project_staff_response(
                    r.binding,
                    "This report cannot be displayed within the client text limits.",
                    0,
                    limits,
                )
                .map_err(|e| format!("private player command text: {e:?}"))?;
                self.staff.output.push_back(batch(notice.messages)?);
                return Ok(());
            };
            for msg in encoded.messages {
                if messages.len() >= limits.max_messages.min(64)
                    || bytes.saturating_add(msg.bytes.len()) > limits.max_bytes
                {
                    commands.push(batch(std::mem::take(&mut messages))?);
                    bytes = 0;
                }
                bytes += msg.bytes.len();
                messages.push(msg);
            }
        }
        if !messages.is_empty() {
            commands.push(batch(messages)?);
        }
        self.staff.output.extend(commands);
        Ok(())
    }
}

//! Native coverage labels deliberately distinguish catalog provenance from execution.
use super::*;
use bace_admin::{
    CommandCompatibility,
    command_catalog::{CommandSpec, commands},
    command_compatibility,
};
/// Catalog membership and typed parsing do not imply a live owner. Keep this
/// ingress list aligned with the concrete simulation, staff service and shard
/// dispatchers below; a newly imported ACE command starts unsupported.
pub(super) fn live_in_world_name(name: &str) -> bool {
    player::handles(name)
        || matches!(
            name,
            "time"
                | "home"
                | "save"
                | "teletype"
                | "teleto"
                | "teletome"
                | "telereturn"
                | "telepoi"
                | "teledungeon"
                | "teleloc"
                | "telexyz"
                | "listplayers"
                | "ban"
                | "unban"
                | "banlist"
                | "boot"
                | "grantxp"
                | "grantluminance"
                | "acecommands"
                | "acehelp"
                | "myiid"
                | "barbershop"
                | "whoami"
                | "pk"
                | "pktimer"
                | "myloc"
                | "gps"
                | "dist"
                | "fellow-dist"
                | "targetloc"
                | "getenchantments"
                | "heal"
                | "accountcreate"
                | "accountget"
                | "set-accountaccess"
                | "set-accountpassword"
                | "passwd"
                | "gag"
                | "ungag"
                | "gamecast"
                | "gamecastlocal"
                | "gamecastemote"
                | "gamecastlocalemote"
                | "we"
                | "castspell"
                | "mrt"
                | "run"
                | "buff"
                | "fellowbuff"
                | "removespell"
                | "addspell"
                | "addtitle"
                | "addalltitles"
                | "regen"
                | "cancel-shutdown"
                | "set-shutdown-interval"
                | "stop-now"
                | "shutdown"
                | "world"
        )
}
fn status(spec: &CommandSpec) -> String {
    match command_compatibility(spec) {
        CommandCompatibility::SourceTodo => "unsupported: source TODO".into(),
        CommandCompatibility::Incompatible(reason) => {
            format!("intentionally incompatible: {reason}")
        }
        CommandCompatibility::NativeOwnerRequired => match spec.name {
            "house-select" => "ACE legacy multihouse migration unavailable".into(),
            "reportbug" | "myquests" | "config" | "aceversion" => "optional player command".into(),
            name if player::handles(name) => "native player command".into(),
            "teledist" => "parsed only; live owner route unavailable".into(),
            "save" => "native durable Sanctuary and Save1 through Save9".into(),
            "teletype" => {
                "native Location, Sanctuary, portal links, quick saves and staff return".into()
            }
            "home" | "teleto" | "teletome" | "telereturn" | "teleloc" | "telexyz" | "telepoi"
            | "teledungeon" => "native authorized teleport through the portal service".into(),
            "regen" => {
                "native selected-generator route; generator lifecycle retains effects".into()
            }
            "dist" => "native distance to the last appraised combatant".into(),
            "fellow-dist" => "native fellowship distances and kill XP scalars".into(),
            "targetloc" => {
                "native selected-target four-line route; explicit GUID lookup unsupported".into()
            }
            "getenchantments" => {
                "native selected-target route; target owner state may be unavailable".into()
            }
            "myloc" => "native authoritative three-line self-position route".into(),
            "gps" => "native authoritative one-line Developer GPS route".into(),
            "mrt" => "native session-only Sentinel housing barrier toggle".into(),
            "pk" => "native Developer self PK status and level route".into(),
            "pktimer" => "native Developer self PK activity timer route".into(),
            "barbershop" => "native private Developer barber window".into(),
            "whoami" => "native private Developer GUID inspection route".into(),
            "listplayers" => {
                "native entered-session Developer listing; host Console route unavailable".into()
            }
            "time" => "native in-world route; host console route unavailable".into(),
            "heal" => "native player-heal route; source rejection chat".into(),
            "boot" => {
                "native online-session boot route; final packet and Audit feed retained".into()
            }
            "ban" | "unban" | "banlist" => {
                "native durable account-ban route; Audit and online boot follow receipt".into()
            }
            "gag"
            | "ungag"
            | "acecommands"
            | "acehelp"
            | "myiid"
            | "grantxp"
            | "grantluminance"
            | "run"
            | "castspell"
            | "buff"
            | "fellowbuff"
            | "addspell"
            | "addtitle"
            | "addalltitles"
            | "removespell"
            | "accountcreate"
            | "accountget"
            | "set-accountaccess"
            | "set-accountpassword"
            | "passwd"
            | "cancel-shutdown"
            | "set-shutdown-interval"
            | "stop-now"
            | "shutdown"
            | "world"
            | "gamecast"
            | "gamecastlocal"
            | "gamecastemote"
            | "gamecastlocalemote"
            | "we" => {
                "native route; required assets, target and durable receipts still apply".into()
            }
            _ => "compatible candidate; live owner not wired".into(),
        },
    }
}
impl GameRuntime {
    pub(in crate::game_runtime::staff) fn apply_staff_help(
        &mut self,
        key: SessionKey,
        context: ActionContext,
        command: &bace_admin::AuthorizedCommand,
        principal: bace_auth::StaffPrincipal,
    ) -> Result<bool, String> {
        if !matches!(command.spec.name, "acehelp" | "acecommands") {
            return Ok(false);
        }
        if !self.staff.output.is_empty() {
            return Err("staff help output is still pending".into());
        }
        let query = command
            .arguments
            .first()
            .map(|s| s.trim_start_matches(['@', '/']).to_lowercase());
        let specific = command.spec.name == "acehelp" && query.as_deref() != Some("commands");
        let exact_access = query
            .as_deref()
            .and_then(|q| match q {
                "player" | "0" => Some(0),
                "advocate" | "1" => Some(1),
                "sentinel" | "2" => Some(2),
                "envoy" | "3" => Some(3),
                "developer" | "4" => Some(4),
                "admin" | "5" => Some(5),
                _ => None,
            })
            .filter(|level| !specific && *level <= principal.account_access as u8);
        let mut specs: Vec<_> = commands()
            .filter(|spec| {
                !spec.console_only
                    && exact_access.map_or(
                        spec.access as u8 <= principal.account_access as u8,
                        |level| spec.access as u8 == level,
                    )
            })
            .filter(|spec| {
                if specific {
                    return query.as_deref() == Some(spec.name);
                }
                exact_access.is_some()
                    || query.as_ref().is_none_or(|query| {
                        query == "commands"
                            || spec.name.to_lowercase().contains(query)
                            || spec.description.to_lowercase().contains(query)
                            || format!("{:?}", spec.access).to_lowercase().contains(query)
                    })
            })
            .collect();
        specs.sort_by_key(|s| s.name);
        let lines = if specific {
            match (query.as_deref(), specs.first()) {
                (None, _) => vec!["Note: You may substitute a forward slash (/) for the at symbol (@).\nUse @help for client commands, @acecommands for server commands and @acehelp <command> for details.".into()],
                (_, Some(spec)) => vec![format!("@{} - {}\nUsage: @{} {}\n{}", spec.name, spec.description, spec.name, spec.usage, status(spec))],
                (_, None) => vec!["Unknown command. Use @acecommands to list available commands.".into()],
            }
        } else {
            let mut lines =
                vec!["BetterACE command catalog. Use @acehelp <command> for details.".into()];
            lines.extend(
                specs.into_iter().map(|spec| {
                    format!("@{} [{}] - {}", spec.name, status(spec), spec.description)
                }),
            );
            lines
        };
        let replica = self
            .players
            .replication(context.actor)
            .ok_or("staff help recipient missing")?;
        if replica.key != key
            || replica.binding.session != context.session
            || replica.binding.account != context.account
        {
            return Err("staff help binding mismatch".into());
        }
        self.player_text(
            context,
            lines,
            bace_replication::BatchLimits {
                max_messages: 64,
                max_bytes: self.limits.message_bytes,
                max_message_bytes: self.limits.message_bytes,
                max_string_bytes: 8192,
            },
        )?;
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn help_does_not_label_catalog_or_selection_as_implemented() {
        for (name, expected) in [
            ("forcegc", "intentionally incompatible"),
            ("deaf", "source TODO"),
            ("gag", "native route"),
            ("heal", "native player-heal route"),
            ("boot", "native online-session boot route"),
            ("gamecast", "native route"),
            ("myiid", "native route"),
            ("barbershop", "private Developer barber window"),
            ("whoami", "private Developer GUID inspection route"),
            ("listplayers", "entered-session Developer listing"),
            ("myloc", "three-line self-position route"),
            ("gps", "one-line Developer GPS route"),
            ("time", "native in-world route"),
            ("dist", "distance to the last appraised combatant"),
            ("fellow-dist", "fellowship distances and kill XP scalars"),
            ("targetloc", "selected-target four-line route"),
            ("getenchantments", "selected-target route"),
            ("teleloc", "native authorized teleport"),
            ("regen", "native selected-generator route"),
        ] {
            assert!(status(bace_admin::command_catalog::command(name).unwrap()).contains(expected));
        }
    }
    #[test]
    fn live_ingress_audit_excludes_parsed_and_catalog_only_commands() {
        for name in ["teledist", "forcegc", "deaf", "show-allegiances"] {
            assert!(!live_in_world_name(name), "{name}");
        }
        for name in [
            "home",
            "save",
            "teletype",
            "teleto",
            "barbershop",
            "teletome",
            "telereturn",
            "telepoi",
            "teledungeon",
            "teleloc",
            "telexyz",
            "ban",
            "boot",
            "dist",
            "fellow-dist",
            "targetloc",
            "regen",
            "world",
            "heal",
            "pk",
            "pktimer",
            "addtitle",
            "addalltitles",
        ] {
            assert!(live_in_world_name(name), "{name}");
        }
        for spec in commands().filter(|spec| live_in_world_name(spec.name)) {
            assert!(
                matches!(
                    command_compatibility(spec),
                    CommandCompatibility::NativeOwnerRequired
                ),
                "@{} has no compatible source route",
                spec.name
            );
        }
    }
}

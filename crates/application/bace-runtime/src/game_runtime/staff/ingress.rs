use super::*;
use crate::game_runtime::social::SocialIngress;
use crate::staff_game_dispatch::{
    PreparedStaffGame, StaffGameInput, dispatch_staff_game_command, prepare_staff_line,
};
use bace_admin::StaffTarget;
use bace_auth::{CharacterPrivileges, StaffPrincipal};
impl GameRuntime {
    pub(in crate::game_runtime) fn start_player_forget(
        &mut self,
        key: SessionKey,
        context: ActionContext,
        spell: u16,
    ) -> Result<crate::game_runtime::magic::MagicIngress, String> {
        use crate::game_runtime::magic::MagicIngress;
        if self.staff.has_pending() {
            return Ok(MagicIngress::Blocked);
        }
        let token = self.token()?;
        self.staff.pending = Some(Pending {
            key,
            context,
            token,
            phase: Phase::Command(Box::new(StaffCommand {
                token,
                action: bace_gameplay_api::staff::StaffAction::ForgetSpell { context, spell },
            })),
        });
        self.staff.failure = None;
        Ok(MagicIngress::Accepted)
    }
    pub(in crate::game_runtime) fn handle_staff_dispatch(
        &mut self,
        key: SessionKey,
        dispatch: GameplayDispatch,
    ) -> Result<SocialIngress, String> {
        if self.staff.has_pending() {
            return Ok(SocialIngress::Blocked);
        }
        let session = self.sessions.get(&key).ok_or("staff session missing")?;
        let loading = session.loading.as_ref().ok_or("staff player not loaded")?;
        let context = match &dispatch {
            GameplayDispatch::StaffLine { context, .. }
            | GameplayDispatch::Map { context, .. }
            | GameplayDispatch::TargetQuery { context, .. } => *context,
            _ => return Ok(SocialIngress::Unsupported),
        };
        if !self.players.entered(context.actor)
            || loading.loaded.binding.actor != context.actor
            || loading.loaded.binding.account != context.account
            || loading.loaded.binding.session != context.session
        {
            return Err("staff authenticated binding mismatch".into());
        }
        if let GameplayDispatch::StaffLine { line, .. } = &dispatch {
            let parsed = match bace_admin::parse_command(line) {
                Ok(parsed) => parsed,
                Err(_) => return self.reject_unavailable_staff_line(key, context),
            };
            let (name, arguments) = if parsed.name.eq_ignore_ascii_case("sudo") {
                match parsed.arguments.split_first() {
                    Some((name, arguments)) => (name.as_str(), arguments),
                    None => return self.reject_unavailable_staff_line(key, context),
                }
            } else {
                (parsed.name.as_str(), parsed.arguments.as_slice())
            };
            let name = name.to_ascii_lowercase();
            // The pinned targetloc GUID form needs current-landblock/global
            // lookup; all catalog-only and parsed-only commands stay outside
            // the capture lane so they cannot hold a session indefinitely.
            if !help::live_in_world_name(&name) || (name == "targetloc" && !arguments.is_empty()) {
                return self.reject_unavailable_staff_line(key, context);
            }
        }
        let token = self.token()?;
        let request = match dispatch {
            GameplayDispatch::TargetQuery { kind, target, .. } => StaffRequest::Query(kind, target),
            GameplayDispatch::Map { request, .. } => StaffRequest::Map(request),
            GameplayDispatch::StaffLine { line, .. } => StaffRequest::Line(line),
            _ => unreachable!(),
        };
        self.staff.pending = Some(Pending {
            key,
            context,
            token,
            phase: Phase::Capture(request),
        });
        self.staff.failure = None;
        Ok(SocialIngress::Accepted)
    }
    fn reject_unavailable_staff_line(
        &mut self,
        key: SessionKey,
        context: ActionContext,
    ) -> Result<SocialIngress, String> {
        if self.staff.output.len() >= self.limits.messages {
            return Ok(SocialIngress::Blocked);
        }
        let recipient = self
            .players
            .replication(context.actor)
            .ok_or("staff unavailable recipient missing")?;
        if recipient.key != key
            || recipient.binding.account != context.account
            || recipient.binding.session != context.session
        {
            return Err("staff unavailable recipient binding mismatch".into());
        }
        let batch = bace_replication::project_staff_response(
            recipient.binding,
            "This command is unsupported.",
            0,
            bace_replication::BatchLimits {
                max_messages: 1,
                max_bytes: self.limits.message_bytes,
                max_message_bytes: self.limits.message_bytes,
                max_string_bytes: 4096,
            },
        )
        .map_err(|error| format!("staff unavailable output: {error:?}"))?;
        self.staff.output.push_back(
            crate::game_messages::session_batch_command(key, batch)
                .map_err(|error| error.to_string())?,
        );
        Ok(SocialIngress::Accepted)
    }
    pub(super) fn prepare_staff_captured(
        &mut self,
        pending: &Pending,
        request: &StaffRequest,
        snapshot: &bace_simulation::PlayerReadSnapshot,
        unix: u64,
    ) -> Result<Option<Phase>, String> {
        let registration = snapshot
            .staff()
            .ok_or("staff live registration unavailable")?;
        if registration.binding != snapshot.binding() {
            return Err("staff live registration binding mismatch".into());
        }
        let p = registration.privileges;
        let principal = StaffPrincipal {
            account_access: bace_auth::AccessLevel::try_from(p.account_access)
                .map_err(|_| "staff access level")?,
            in_world: true,
            character: CharacterPrivileges {
                advocate: p.advocate,
                sentinel: p.sentinel,
                envoy: p.envoy,
                developer: p.developer,
                admin: p.admin,
                psr: p.psr,
            },
        };
        let context = pending.context;
        let token = pending.token;
        let phase = match request {
            StaffRequest::RefreshOptions => {
                self.refresh_player_options(pending, snapshot, unix)?;
                return Ok(None);
            }
            StaffRequest::Query(kind, target) => {
                let mana = if *kind == bace_gameplay_api::selection::TargetQueryKind::ItemMana {
                    if let Some(item) = snapshot.items().iter().find(|i| i.id == *target) {
                        let sources = self.online_saves.captured_inventory_baselines(snapshot)?;
                        let saved = sources
                            .iter()
                            .find(|s| {
                                s.entity.object_id == target.0
                                    && s.entity.state.weenie_id == item.template
                            })
                            .ok_or("query item source unavailable")?;
                        let property = |id| {
                            saved
                                .entity
                                .state
                                .properties
                                .ints
                                .iter()
                                .find(|p| p.id == id)
                                .map(|p| p.value)
                        };
                        Some(bace_gameplay_api::selection::PreparedItemManaQuery {
                            revision: item.revision,
                            current: property(107),
                            maximum: property(108),
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };
                Phase::Command(Box::new(StaffCommand {
                    token,
                    action: bace_gameplay_api::staff::StaffAction::QueryTarget {
                        context,
                        kind: *kind,
                        target: *target,
                        mana,
                    },
                }))
            }

            StaffRequest::Map(request) => {
                if !principal.character.map_teleport() {
                    return Ok(None);
                }
                Phase::MapPrepare(StaffMapWork {
                    token,
                    request: *request,
                    expected_epoch: snapshot.entry_physics().epoch(),
                })
            }
            StaffRequest::Line(line) => {
                // GameActionTalk leaves unauthorized requests unanswered. Never
                // keep an untrusted syntax or permission failure in the shared
                // retry lane, where it would block every later staff command.
                let operation = match prepare_staff_line(line, principal) {
                    Ok(operation) => operation,
                    Err(bace_admin::CommandError::InvalidParameterCount) => {
                        // Never include untrusted arguments (including credentials)
                        // in the usage reply, or disclose elevated command names.
                        let spec = bace_admin::parse_command(line)
                            .ok()
                            .and_then(|parsed| bace_admin::command_catalog::command(&parsed.name))
                            .filter(|spec| spec.access == bace_auth::AccessLevel::Player);
                        return Ok(spec.map(|spec| {
                            Phase::Notice(format!("Usage: @{} {}", spec.name, spec.usage))
                        }));
                    }
                    Err(_) => return Ok(None),
                };
                if player::handles(operation.command().spec.name) {
                    return self.player_command(pending, snapshot, operation.command());
                }
                if let Some((teleport, sudo)) = operation.teleport() {
                    return Ok(Some(
                        self.prepare_staff_teleport(pending, snapshot, teleport, sudo),
                    ));
                }
                // Names resolve only to accepted online bindings; no synthetic
                // player presence or guessed target identity enters the owner.
                let mut names = BTreeMap::new();
                for session in self.sessions.values() {
                    if let Some(loading) = &session.loading
                        && self.players.entered(loading.loaded.binding.actor)
                    {
                        names.insert(
                            loading.loaded.player.player.name.to_lowercase(),
                            loading.loaded.binding.actor,
                        );
                    }
                }
                let buff = operation.is_buff();
                let online_target = operation.is_direct_reward() || buff;
                let prepared = dispatch_staff_game_command(
                    StaffGameInput {
                        line,
                        principal,
                        context,
                        token,
                        definitions: &self.staff.definitions,
                    },
                    operation,
                    |target| match target {
                        StaffTarget::SelfActor => Ok(context.actor),
                        StaffTarget::Named(name) if online_target => {
                            online_player_target(&names, &name).ok_or_else(|| missing_player(&name))
                        }
                        StaffTarget::Named(name) => names
                            .get(&name.trim_start_matches('+').to_lowercase())
                            .copied()
                            .ok_or_else(|| "staff named player is not online".into()),
                        StaffTarget::Selected => snapshot
                            .target_selection()
                            .ok_or("staff selection owner unavailable")?
                            .requested_appraisal
                            .ok_or_else(|| "GetLastAppraisedObject() - no appraisal target".into()),
                        StaffTarget::SelectedGenerator => snapshot
                            .target_selection()
                            .ok_or_else(|| "staff selection owner unavailable".to_owned())
                            .map(|selection| {
                                // ACE HandleRegen silently does nothing with no selection.
                                // EntityId(0) is the explicit no-target operation input.
                                selected_generator_target(&selection)
                                    .unwrap_or(bace_types::EntityId(0))
                            }),
                        StaffTarget::SelectedOrSelf => {
                            let selected = snapshot
                                .target_selection()
                                .ok_or("staff selection owner unavailable")?;
                            Ok(selected
                                .health
                                .or(selected.mana)
                                .or(selected.current_appraisal)
                                .unwrap_or(context.actor))
                        }
                    },
                );
                // A missing online recipient is terminal input, not retryable work.
                let prepared = match prepared {
                    Err(text) if buff && text.len() <= 4096 => {
                        return Ok(Some(Phase::Notice(text)));
                    }
                    Err(_) if online_target => return Ok(None),
                    other => other?,
                };
                match prepared {
                    PreparedStaffGame::Simulation(mut command) => {
                        if let bace_gameplay_api::staff::StaffAction::Heal {
                            target,
                            target_name,
                            ..
                        } = &mut command.action
                            && let Some(name) =
                                self.visibility.service.registered_object_name(*target)
                        {
                            if name.is_empty() || name.len() > 2048 {
                                return Err("staff heal accepted target name bounds".into());
                            }
                            *target_name = Some(name.to_owned());
                        }
                        self.prepare_staff_native(pending, request, command, snapshot, unix)?
                    }
                    PreparedStaffGame::Other(command) => Phase::Other {
                        line: line.clone(),
                        command,
                        principal,
                    },
                }
            }
        };
        Ok(Some(phase))
    }
}

// Pinned CommandParameterHelpers.OnlinePlayerNameOrIid resolves a single
// decimal uint as an IID. Only accepted, entered bindings may qualify.
fn online_player_target(
    names: &BTreeMap<String, bace_types::EntityId>,
    name: &str,
) -> Option<bace_types::EntityId> {
    if let Ok(id) = name.parse::<u32>() {
        names.values().find(|actor| actor.0 == id).copied()
    } else {
        names
            .get(&name.trim_start_matches('+').to_lowercase())
            .copied()
    }
}
fn missing_player(name: &str) -> String {
    match name.parse::<u32>() {
        Ok(iid) => format!("Unable to find player with iid {iid}"),
        Err(_) => format!("Unable to find player {name}"),
    }
}
fn selected_generator_target(
    selection: &bace_gameplay_api::selection::TargetSelection,
) -> Option<bace_types::EntityId> {
    selection
        .health
        .or(selection.mana)
        .or(selection.current_appraisal)
}

#[cfg(test)]
mod generator_selection_tests {
    use super::*;

    #[test]
    fn ace_regen_uses_health_then_mana_then_current_appraisal() {
        let mut selected = bace_gameplay_api::selection::TargetSelection {
            health: Some(bace_types::EntityId(1)),
            mana: Some(bace_types::EntityId(2)),
            requested_appraisal: Some(bace_types::EntityId(3)),
            current_appraisal: Some(bace_types::EntityId(4)),
            ..Default::default()
        };
        assert_eq!(selected_generator_target(&selected), selected.health);
        selected.health = None;
        assert_eq!(selected_generator_target(&selected), selected.mana);
        selected.mana = None;
        assert_eq!(
            selected_generator_target(&selected),
            selected.current_appraisal
        );
        selected.current_appraisal = None;
        assert_eq!(selected_generator_target(&selected), None);
    }
}

#[cfg(test)]
mod reward_tests {
    use super::*;
    use bace_auth::AccessLevel;
    use bace_gameplay_api::{ActionContext, SessionId, staff::StaffAction};
    use bace_types::{AccountId, EntityId};

    #[test]
    fn grants_and_sentinel_buffs_resolve_self_multi_word_name_and_online_decimal_iid() {
        assert_eq!(
            missing_player("1342177282"),
            "Unable to find player with iid 1342177282"
        );
        assert_eq!(
            missing_player("Mighty Hero"),
            "Unable to find player Mighty Hero"
        );
        let names = BTreeMap::from([("mighty hero".to_owned(), EntityId(0x50000001))]);
        let principal = StaffPrincipal {
            account_access: AccessLevel::Admin,
            character: CharacterPrivileges {
                admin: true,
                ..Default::default()
            },
            in_world: true,
        };
        let context = ActionContext {
            actor: EntityId(1),
            account: AccountId(2),
            session: SessionId(3),
            sequence: 4,
        };
        for (line, target) in [
            ("@buff", Some(EntityId(1))),
            ("@buff 7", Some(EntityId(1))),
            ("@buff -1", None),
            ("@buff Mighty Hero", Some(EntityId(0x50000001))),
            ("@buff Mighty Hero, 7", Some(EntityId(0x50000001))),
            ("@buff Mighty Hero 18446744073709551616", None),
            ("@fellowbuff Mighty Hero", Some(EntityId(0x50000001))),
            ("@buff 1342177281 7", Some(EntityId(0x50000001))),
            ("@fellowbuff 1342177281", Some(EntityId(0x50000001))),
            ("@fellowbuff 1342177282", None),
            ("@grantluminance 100", Some(EntityId(1))),
            (
                "@grantluminance Mighty Hero 100",
                Some(EntityId(0x50000001)),
            ),
            ("@grantxp Mighty Hero 100", Some(EntityId(0x50000001))),
            ("@grantluminance 1342177281 100", Some(EntityId(0x50000001))),
            ("@grantluminance 1342177282 100", None),
            ("@grantluminance 0", None),
            ("@grantluminance -1", None),
            ("@grantluminance 9223372036854775808", None),
        ] {
            let resolved = crate::staff_game_dispatch::prepare_staff_game_command(
                StaffGameInput {
                    line,
                    principal,
                    context,
                    token: 5,
                    definitions: &[],
                },
                |target| match target {
                    StaffTarget::SelfActor => Ok(context.actor),
                    StaffTarget::Named(name) => {
                        online_player_target(&names, &name).ok_or("offline".into())
                    }
                    _ => panic!("unexpected target"),
                },
            );
            if let Some(id) = target {
                let PreparedStaffGame::Simulation(command) = resolved.unwrap() else {
                    panic!("not routed")
                };
                match command.action {
                    StaffAction::Buff {
                        target,
                        fellowship,
                        maximum_level,
                        ..
                    } => {
                        assert_eq!(target, id);
                        assert_eq!(fellowship, line.starts_with("@fellowbuff"));
                        assert_eq!(maximum_level, if line.ends_with(" 7") { 7 } else { 8 });
                    }
                    StaffAction::GrantExperience {
                        target,
                        amount: 100,
                        ..
                    } if line.starts_with("@grantxp") => assert_eq!(target, id),
                    StaffAction::GrantLuminance {
                        target,
                        amount: 100,
                        ..
                    } if line.starts_with("@grantluminance") => assert_eq!(target, id),
                    _ => panic!("wrong grant owner"),
                }
            } else {
                assert!(resolved.is_err(), "{line}");
            }
        }
    }
}

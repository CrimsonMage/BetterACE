//! Catalog-authorized typed dispatch; live Kernel staff authority is rechecked.
//! Remaining owner families retain the authorized request rather than report success.
use bace_admin::{
    AuthorizedCommand, Inspection, StaffOperation, StaffTarget, authorize_command, parse_command,
    prepare_staff_operation,
};
use bace_auth::StaffPrincipal;
use bace_gameplay_api::{
    ActionContext,
    staff::{StaffAction, StaffBaneItem, StaffCommand, StaffInspection, StaffSpellDefinition},
};
use bace_types::EntityId;
pub struct StaffGameInput<'a> {
    pub line: &'a str,
    pub principal: StaffPrincipal,
    pub context: ActionContext,
    pub token: u64,
    pub definitions: &'a [StaffSpellDefinition],
    pub equipment: Vec<StaffBaneItem>,
}
pub enum PreparedStaffGame {
    Simulation(Box<StaffCommand>),
    Other(AuthorizedCommand),
}
pub fn prepare_staff_game_command(
    input: StaffGameInput<'_>,
    resolve: impl FnMut(StaffTarget) -> Result<EntityId, String>,
) -> Result<PreparedStaffGame, String> {
    let prepared = prepare_staff_line(input.line, input.principal)
        .map_err(|error| format!("staff command rejected: {error:?}"))?;
    dispatch_staff_game_command(input, prepared, resolve)
}

pub(crate) struct PreparedStaffLine(AuthorizedCommand, Option<StaffOperation>);
impl PreparedStaffLine {
    pub(crate) fn teleport(&self) -> Option<(&bace_admin::TeleportOperation, bool)> {
        match &self.1 {
            Some(StaffOperation::Teleport(operation)) => Some((operation, self.0.sudo)),
            _ => None,
        }
    }
    pub(crate) fn is_direct_reward(&self) -> bool {
        matches!(
            self.1,
            Some(StaffOperation::GrantExperience { .. } | StaffOperation::GrantLuminance { .. })
        )
    }
}
pub(crate) fn prepare_staff_line(
    line: &str,
    principal: StaffPrincipal,
) -> Result<PreparedStaffLine, bace_admin::CommandError> {
    let authorized = authorize_command(parse_command(line)?, Some(principal))?;
    let operation = prepare_staff_operation(&authorized)?;
    Ok(PreparedStaffLine(authorized, operation))
}

pub(crate) fn dispatch_staff_game_command(
    input: StaffGameInput<'_>,
    PreparedStaffLine(authorized, operation): PreparedStaffLine,
    mut resolve: impl FnMut(StaffTarget) -> Result<EntityId, String>,
) -> Result<PreparedStaffGame, String> {
    if input.token == 0 || input.equipment.len() > 4096 {
        return Err("staff command identity/capacity".into());
    }
    let Some(operation) = operation else {
        return Ok(PreparedStaffGame::Other(authorized));
    };
    let context = input.context;
    let sudo = authorized.sudo;
    let action = match operation {
        StaffOperation::AddTitles(title) => StaffAction::AddTitles {
            context,
            title,
            sudo,
        },
        StaffOperation::PlayerKiller(mode) => StaffAction::PlayerKiller {
            context,
            mode,
            sudo,
        },
        StaffOperation::Broadcast { text, emote, local } => StaffAction::Broadcast {
            context,
            text,
            emote,
            local,
            sudo,
        },
        StaffOperation::GrantExperience { target, amount } => StaffAction::GrantExperience {
            context,
            target: resolve(target)?,
            amount,
            sudo,
        },
        StaffOperation::GrantLuminance { target, amount } => StaffAction::GrantLuminance {
            context,
            target: resolve(target)?,
            amount,
            sudo,
        },
        StaffOperation::Regenerate { target } => StaffAction::Regenerate {
            context,
            target: resolve(target)?,
            sudo,
        },
        StaffOperation::Run(mode) => StaffAction::Run {
            context,
            mode,
            sudo,
        },
        StaffOperation::CastSpell { spell, target } => {
            let definition = input
                .definitions
                .iter()
                .find(|d| d.spell == spell)
                .ok_or("spell not found")?;
            let target = if definition.targeted {
                Some(resolve(target)?)
            } else {
                None
            };
            StaffAction::CastSpell {
                context,
                target,
                spell,
                sudo,
            }
        }
        StaffOperation::Buff {
            target,
            maximum_level,
            fellowship,
        } => StaffAction::Buff {
            context,
            target: resolve(target)?,
            fellowship,
            maximum_level,
            equipment: input.equipment,
            sudo,
        },
        StaffOperation::AddSpell { spell } | StaffOperation::RemoveSpell { spell } => {
            let learn = authorized.spec.name == "addspell";
            let spell = crate::staff_magic_assets::resolve_staff_spell_name(
                &spell,
                input.definitions,
                learn,
            )
            .ok_or("invalid spell name")?;
            StaffAction::Spellbook {
                context,
                spell,
                learn,
                sudo,
            }
        }
        StaffOperation::Heal { target } => StaffAction::Heal {
            context,
            target: resolve(target)?,
            target_name: None,
            sudo,
        },
        StaffOperation::Barber => StaffAction::Barber { context, sudo },
        StaffOperation::Inspect { target, kind } => StaffAction::Inspect {
            context,
            target: resolve(target)?,
            kind: match kind {
                Inspection::Identity => StaffInspection::Identity,
                Inspection::WhoAmI => StaffInspection::WhoAmI,
                Inspection::SelfPosition => StaffInspection::SelfPosition,
                Inspection::Gps => StaffInspection::Gps,
                Inspection::Position => StaffInspection::Position,
                Inspection::Enchantments => StaffInspection::Enchantments,
                Inspection::Vitals => StaffInspection::Vitals,
            },
            sudo,
        },
        _ => return Ok(PreparedStaffGame::Other(authorized)),
    };
    Ok(PreparedStaffGame::Simulation(Box::new(StaffCommand {
        token: input.token,
        action,
    })))
}
/// Source (WeenieType.Clothing || IsShield) && ResistMagic < 9999.
/// Caller ties this immutable metadata to the accepted revision; Kernel verifies it.
pub fn prepare_staff_bane_item(
    item: EntityId,
    revision: u64,
    source: &bace_content::WeenieV1,
) -> Result<StaffBaneItem, String> {
    if item.0 == 0 {
        return Err("invalid buff equipment identity".into());
    }
    let value = |id| {
        source
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map_or(0, |p| p.value)
    };
    Ok(StaffBaneItem {
        item,
        revision,
        template: source.weenie_id,
        eligible: (source.weenie_type == 2 || value(51) == 4) && value(36) < 9999,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_auth::{AccessLevel, CharacterPrivileges};
    use bace_gameplay_api::SessionId;
    use bace_types::AccountId;

    #[test]
    fn pk_and_title_commands_are_developer_only_in_world_self_actions() {
        use bace_gameplay_api::staff::StaffPkMode as Mode;
        let context = ActionContext {
            actor: EntityId(0x5000_0001),
            account: AccountId(7),
            session: SessionId(9),
            sequence: 11,
        };
        let issue = |line: &str, principal| {
            prepare_staff_game_command(
                StaffGameInput {
                    line,
                    principal,
                    context,
                    token: 1,
                    definitions: &[],
                    equipment: vec![],
                },
                |_| panic!("Self commands never resolve a selected or named target"),
            )
        };
        let dev = StaffPrincipal {
            account_access: AccessLevel::Developer,
            character: CharacterPrivileges::from_account(AccessLevel::Developer),
            in_world: true,
        };
        let cloaked = StaffPrincipal {
            character: Default::default(),
            ..dev
        };
        for (line, mode) in [
            ("@pk", Mode::Inspect),
            ("@PK Pk", Mode::Pk),
            ("@pk NPK", Mode::Npk),
            ("@pk pkl extra", Mode::PkLite),
            ("@pk free", Mode::Free),
            ("@pktimer", Mode::UpdateTimer),
        ] {
            assert!(issue(line, cloaked).is_err());
            assert!(
                issue(
                    line,
                    StaffPrincipal {
                        in_world: false,
                        ..dev
                    }
                )
                .is_err()
            );
            let PreparedStaffGame::Simulation(cmd) = issue(line, dev).unwrap() else {
                panic!("missing handler")
            };
            assert_eq!(
                cmd.action,
                StaffAction::PlayerKiller {
                    context,
                    mode,
                    sudo: false
                }
            );
        }
        for (line, title) in [("@addtitle 894", Some(894)), ("@addalltitles", None)] {
            assert!(issue(line, cloaked).is_err());
            assert!(
                issue(
                    line,
                    StaffPrincipal {
                        in_world: false,
                        ..dev
                    }
                )
                .is_err()
            );
            let PreparedStaffGame::Simulation(cmd) = issue(line, dev).unwrap() else {
                panic!("missing title handler")
            };
            assert_eq!(
                cmd.action,
                StaffAction::AddTitles {
                    context,
                    title,
                    sudo: false
                }
            );
        }
        for line in [
            "@addtitle",
            "@addtitle abc",
            "@addtitle 4294967296",
            "@pk pky",
        ] {
            assert!(issue(line, dev).is_err());
        }
        assert!(
            issue(
                "@sudo pk free",
                StaffPrincipal {
                    account_access: AccessLevel::Player,
                    ..cloaked
                }
            )
            .is_err()
        );
        let PreparedStaffGame::Simulation(cmd) = issue("@sudo pk free", cloaked).unwrap() else {
            panic!("missing sudo handler")
        };
        assert_eq!(
            cmd.action,
            StaffAction::PlayerKiller {
                context,
                mode: Mode::Free,
                sudo: true
            }
        );
    }

    #[test]
    fn developer_myloc_dispatches_only_the_authoritative_self_inspection() {
        let context = ActionContext {
            actor: EntityId(0x5000_0001),
            account: AccountId(7),
            session: SessionId(9),
            sequence: 11,
        };
        let prepared = prepare_staff_game_command(
            StaffGameInput {
                line: "@myloc",
                principal: StaffPrincipal {
                    account_access: AccessLevel::Developer,
                    character: CharacterPrivileges::from_account(AccessLevel::Developer),
                    in_world: true,
                },
                context,
                token: 42,
                definitions: &[],
                equipment: vec![],
            },
            |target| {
                assert_eq!(target, StaffTarget::SelfActor);
                Ok(context.actor)
            },
        )
        .unwrap();
        let PreparedStaffGame::Simulation(command) = prepared else {
            panic!("myloc must reach the simulation owner")
        };
        assert_eq!(
            command.action,
            StaffAction::Inspect {
                context,
                target: context.actor,
                kind: StaffInspection::SelfPosition,
                sudo: false,
            }
        );
    }

    #[test]
    fn developer_gps_dispatches_distinct_authoritative_self_inspection() {
        let context = ActionContext {
            actor: EntityId(0x5000_0001),
            account: AccountId(7),
            session: SessionId(9),
            sequence: 11,
        };
        let prepared = prepare_staff_game_command(
            StaffGameInput {
                line: "@gps",
                principal: StaffPrincipal {
                    account_access: AccessLevel::Developer,
                    character: CharacterPrivileges::from_account(AccessLevel::Developer),
                    in_world: true,
                },
                context,
                token: 42,
                definitions: &[],
                equipment: vec![],
            },
            |target| {
                assert_eq!(target, StaffTarget::SelfActor);
                Ok(context.actor)
            },
        )
        .unwrap();
        let PreparedStaffGame::Simulation(command) = prepared else {
            panic!("gps must reach the simulation owner")
        };
        assert_eq!(
            command.action,
            StaffAction::Inspect {
                context,
                target: context.actor,
                kind: StaffInspection::Gps,
                sudo: false,
            }
        );
    }

    #[test]
    fn developer_barbershop_is_a_self_service_without_selection() {
        let context = ActionContext {
            actor: EntityId(0x5000_0001),
            account: AccountId(7),
            session: SessionId(9),
            sequence: 11,
        };
        let prepared = prepare_staff_game_command(
            StaffGameInput {
                line: "@barbershop",
                principal: StaffPrincipal {
                    account_access: AccessLevel::Developer,
                    character: CharacterPrivileges::from_account(AccessLevel::Developer),
                    in_world: true,
                },
                context,
                token: 43,
                definitions: &[],
                equipment: vec![],
            },
            |_| panic!("barbershop must not resolve a target"),
        )
        .unwrap();
        let PreparedStaffGame::Simulation(command) = prepared else {
            panic!("barbershop must reach simulation")
        };
        assert_eq!(
            command.action,
            StaffAction::Barber {
                context,
                sudo: false
            }
        );
    }

    #[test]
    fn developer_whoami_dispatches_the_distinct_private_guid_inspection() {
        let context = ActionContext {
            actor: EntityId(0x5000_0001),
            account: AccountId(7),
            session: SessionId(9),
            sequence: 11,
        };
        let prepared = prepare_staff_game_command(
            StaffGameInput {
                line: "@whoami",
                principal: StaffPrincipal {
                    account_access: AccessLevel::Developer,
                    character: CharacterPrivileges::from_account(AccessLevel::Developer),
                    in_world: true,
                },
                context,
                token: 43,
                definitions: &[],
                equipment: vec![],
            },
            |target| {
                assert_eq!(target, StaffTarget::SelfActor);
                Ok(context.actor)
            },
        )
        .unwrap();
        let PreparedStaffGame::Simulation(command) = prepared else {
            panic!("whoami must reach simulation")
        };
        assert_eq!(
            command.action,
            StaffAction::Inspect {
                context,
                target: context.actor,
                kind: StaffInspection::WhoAmI,
                sudo: false,
            }
        );
    }

    #[test]
    fn envoy_regen_becomes_one_authoritative_staff_command() {
        let context = ActionContext {
            actor: EntityId(0x5000_0001),
            account: AccountId(7),
            session: SessionId(9),
            sequence: 11,
        };
        let prepared = prepare_staff_game_command(
            StaffGameInput {
                line: "@regen",
                principal: StaffPrincipal {
                    account_access: AccessLevel::Envoy,
                    character: CharacterPrivileges::from_account(AccessLevel::Envoy),
                    in_world: true,
                },
                context,
                token: 42,
                definitions: &[],
                equipment: vec![],
            },
            |target| {
                assert_eq!(target, StaffTarget::SelectedGenerator);
                Ok(EntityId(0x7000_0002))
            },
        )
        .unwrap();
        let PreparedStaffGame::Simulation(command) = prepared else {
            panic!("regen must reach the simulation owner")
        };
        assert_eq!(command.token, 42);
        assert_eq!(
            command.action,
            StaffAction::Regenerate {
                context,
                target: EntityId(0x7000_0002),
                sudo: false,
            }
        );
    }

    #[test]
    fn sentinel_boot_reaches_the_staff_runtime_owner_without_simulation_mutation() {
        let context = ActionContext {
            actor: EntityId(0x5000_0001),
            account: AccountId(7),
            session: SessionId(9),
            sequence: 11,
        };
        let prepared = prepare_staff_game_command(
            StaffGameInput {
                line: "@boot iid 0x50000002, repeated abuse",
                principal: StaffPrincipal {
                    account_access: AccessLevel::Sentinel,
                    character: CharacterPrivileges::from_account(AccessLevel::Sentinel),
                    in_world: true,
                },
                context,
                token: 42,
                definitions: &[],
                equipment: vec![],
            },
            |_| panic!("boot resolves online sessions in the staff runtime"),
        )
        .unwrap();
        let PreparedStaffGame::Other(command) = prepared else {
            panic!("boot must retain its runtime owner")
        };
        assert_eq!(command.spec.name, "boot");
        assert!(matches!(
            bace_admin::prepare_staff_operation(&command).unwrap(),
            Some(StaffOperation::Boot { .. })
        ));
    }
}

//! ACE 47edade3 AdminCommands.HandleTeleportLOC and HandleDebugTeleportXYZ.
//! The requested pose is a candidate. Region activation and the live portal
//! owner must both admit it before the client receives a relocation.
use super::*;
use bace_admin::TeleportOperation;
use bace_gameplay_api::staff::{StaffAction, StaffDestination, StaffTeleportKind};

pub(in crate::game_runtime) struct Lookup {
    expected_epoch: u16,
    sudo: bool,
    job: Job<Result<StaffDestination, String>>,
}

impl GameRuntime {
    pub(super) fn poll_staff_destination(&mut self) {
        let Some(p) = &mut self.staff.pending else {
            return;
        };
        let Phase::Lookup(lookup) = &mut p.phase else {
            return;
        };
        let Poll::Ready(result) = lookup
            .job
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        else {
            return;
        };
        let (expected_epoch, sudo) = (lookup.expected_epoch, lookup.sudo);
        p.phase = match result {
            Ok(destination) => location(p, destination, expected_epoch, sudo),
            Err(message) if message.len() <= 4096 => Phase::Notice(message),
            Err(_) => Phase::Notice("Teleport destination unavailable.".into()),
        };
    }

    pub(super) fn prepare_staff_teleport(
        &self,
        pending: &Pending,
        snapshot: &bace_simulation::PlayerReadSnapshot,
        operation: &TeleportOperation,
        sudo: bool,
    ) -> Phase {
        match operation {
            TeleportOperation::Location(destination) => location(
                pending,
                *destination,
                snapshot.entry_physics().epoch(),
                sudo,
            ),
            TeleportOperation::PointOfInterest(name) | TeleportOperation::Dungeon(name) => {
                let dungeon = matches!(operation, TeleportOperation::Dungeon(_));
                let generation = self.bootstrap.pack.generation.clone();
                let name = name.clone();
                Phase::Lookup(Lookup {
                    expected_epoch: snapshot.entry_physics().epoch(),
                    sudo,
                    job: Box::pin(async move {
                        tokio::task::spawn_blocking(move || {
                            super::destinations::resolve(&generation, dungeon, &name)
                        })
                        .await
                        .map_err(|_| "Teleport lookup unavailable.".to_owned())?
                    }),
                })
            }
            TeleportOperation::ToPlayer(name)
            | TeleportOperation::BringPlayer(name)
            | TeleportOperation::ReturnPlayer(name) => {
                let Some(other) = self
                    .sessions
                    .values()
                    .filter(|s| !s.disconnected && !s.terminated)
                    .filter_map(|s| s.loading.as_ref())
                    .find(|l| {
                        self.players.entered(l.loaded.binding.actor)
                            && l.loaded.player.player.name.eq_ignore_ascii_case(name)
                    })
                    .map(|l| l.loaded.binding)
                else {
                    return Phase::Notice(format!(
                        "Player {} was not found.",
                        name.chars().take(128).collect::<String>()
                    ));
                };
                let kind = match operation {
                    TeleportOperation::ToPlayer(_) => StaffTeleportKind::ToPlayer,
                    TeleportOperation::BringPlayer(_) => StaffTeleportKind::BringPlayer,
                    _ => StaffTeleportKind::ReturnPlayer,
                };
                let command = Box::new(StaffCommand {
                    token: pending.token,
                    action: StaffAction::PlayerTeleport {
                        context: pending.context,
                        other,
                        kind,
                        expected_epoch: snapshot.entry_physics().epoch(),
                        sudo,
                    },
                });
                if kind == StaffTeleportKind::ReturnPlayer {
                    // Only a preload hint. The simulation re-reads slot 27
                    // from this exact online character before staging a move.
                    let Some(saved) =
                        self.online_saves
                            .baseline(other.actor.0)
                            .and_then(|(saved, _, _)| {
                                saved
                                    .player
                                    .entity
                                    .state
                                    .properties
                                    .positions
                                    .iter()
                                    .find(|p| p.id == 27)
                            })
                    else {
                        return Phase::Notice(format!(
                            "Player {name} does not have a return position saved."
                        ));
                    };
                    Phase::MapRegion {
                        block: (saved.value.obj_cell_id >> 16) as u16,
                        command,
                        requested: None,
                    }
                } else {
                    Phase::Command(command)
                }
            }
            _ => Phase::Notice("This teleport command is unsupported.".into()),
        }
    }
}

fn location(p: &Pending, destination: StaffDestination, expected_epoch: u16, sudo: bool) -> Phase {
    let block = (destination.cell >> 16) as u16;
    let position = bace_interactions::PortalPosition {
        cell: destination.cell,
        origin: destination.origin,
        rotation: destination.rotation,
    };
    if position.validate().is_err()
        || !matches!(destination.cell as u16, 1..=64 | 0x100..=0xfffd)
        || destination.origin.iter().any(|x| x.abs() > 1_000_000.0)
    {
        return Phase::Notice("Invalid teleport destination.".into());
    }
    Phase::MapRegion {
        block,
        command: Box::new(StaffCommand {
            token: p.token,
            action: StaffAction::Teleport {
                context: p.context,
                target: p.context.actor,
                destination,
                expected_epoch,
                kind: StaffTeleportKind::Location,
                sudo,
            },
        }),
        requested: None,
    }
}

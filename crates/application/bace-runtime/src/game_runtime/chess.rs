//! Session-fenced chess ingress, opaque piece identity allocation, and replication.
use super::doors::DoorIngress as Ingress;
use super::*;
use crate::visibility_assets::{PreparedVisibilityObject, VisibilitySource};
use bace_gameplay_api::{ActionContext, CharacterBinding};
use bace_simulation::{
    ChessCommand, ChessEvent, ChessNotice as Notice, ChessRequest as Request, Command,
};
use bace_types::EntityId;
use bace_wire::{
    chess::{ChessAction, ChessMessage as Msg},
    opcode::{GameActionType as A, GameMessageOpcode},
};

#[derive(Default)]
pub(super) struct ChessRuntime {
    event: Option<ChessEvent>,
    preparing: Option<Job<Result<Vec<PreparedVisibilityObject>, String>>>,
    ready: Option<Box<ChessCommand>>,
}
impl ChessRuntime {
    pub(super) fn has_pending(&self) -> bool {
        self.event.is_some() || self.preparing.is_some() || self.ready.is_some()
    }
}
impl GameRuntime {
    pub(super) fn handle_chess_message(
        &mut self,
        key: SessionKey,
        message: &bace_transport::ReceivedMessage,
    ) -> Result<Ingress, String> {
        if !message
            .bytes
            .starts_with(&GameMessageOpcode::GameAction.0.to_le_bytes())
        {
            return Ok(Ingress::Unsupported);
        }
        let envelope =
            bace_wire::GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
                .map_err(|e| e.to_string())?;
        let via_use = envelope.action == A::Use;
        let action = match envelope.action {
            A::Use => {
                let Some(raw) = envelope.payload.get(..4) else {
                    return Ok(Ingress::Unsupported);
                };
                ChessAction::Join(u32::from_le_bytes(raw.try_into().expect("DWORD")))
            }
            A::ChessMove | A::ChessJoin | A::ChessQuit | A::ChessMovePass | A::ChessStalemate => {
                let Ok(action) = ChessAction::decode(envelope.action, envelope.payload) else {
                    // A bad square or truncated move cannot become valid on retry.
                    self.diagnostic("warn", "game.chess", "invalid chess action");
                    return Ok(Ingress::Accepted);
                };
                action
            }
            _ => return Ok(Ingress::Unsupported),
        };
        let request = match action {
            ChessAction::Join(raw) => {
                let board = EntityId(raw);
                let Some(world) = self.world.as_ref() else {
                    return Ok(Ingress::Blocked);
                };
                if !self.visibility.service.knows(key, board)
                    || world
                        .regions
                        .appraisal_source(board)
                        .is_none_or(|w| w.weenie_type != 60)
                {
                    return Ok(if via_use {
                        Ingress::Unsupported
                    } else {
                        Ingress::Accepted
                    });
                }
                if via_use && envelope.payload.len() != 4 {
                    self.diagnostic("warn", "game.chess", "invalid board Use length");
                    return Ok(Ingress::Accepted);
                }
                Request::Join { board, via_use }
            }
            ChessAction::Move { from, to } => Request::Move { from, to },
            ChessAction::Stalemate(v) => Request::Stalemate(v),
            ChessAction::Quit => Request::Quit,
            ChessAction::Pass => Request::Pass,
        };
        let Some(session) = self.sessions.get(&key) else {
            return Ok(Ingress::Blocked);
        };
        let Some(loading) = &session.loading else {
            return Ok(Ingress::Blocked);
        };
        let binding = loading.loaded.binding;
        if self.draining
            || session.disconnected
            || session.terminated
            || !self.players.entered(binding.actor)
        {
            return Ok(Ingress::Blocked);
        }
        if session.account.id != binding.account || key.generation != binding.session.0 {
            return Err("chess session binding".into());
        }
        let context = ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence: message.sequence,
        };
        Ok(
            if self
                .simulation
                .input()
                .try_submit(Command::Chess(Box::new(ChessCommand::Action(
                    context, request,
                ))))
                .is_ok()
            {
                Ingress::Accepted
            } else {
                Ingress::Blocked
            },
        )
    }

    pub(super) fn poll_chess(&mut self) -> Result<(), String> {
        for _ in 0..self.limits.work_per_poll {
            if let Some(command) = self.chess.ready.take() {
                if let Err(
                    std::sync::mpsc::TrySendError::Full(Command::Chess(work))
                    | std::sync::mpsc::TrySendError::Disconnected(Command::Chess(work)),
                ) = self.simulation.input().try_submit(Command::Chess(command))
                {
                    self.chess.ready = Some(work);
                    break;
                }
                self.chess.event = None;
            }
            let Some(event) = self
                .chess
                .event
                .take()
                .or_else(|| self.simulation.chess_events().try_recv().ok())
            else {
                break;
            };
            match event {
                ChessEvent::Prepare { board, token, tick } => {
                    self.chess.event = Some(event);
                    if self.chess.preparing.is_none() {
                        self.chess.preparing = Some(self.prepare_chess(token));
                    }
                    let Some(result) = ready(&mut self.chess.preparing) else {
                        break;
                    };
                    let ids = match result.and_then(|objects| self.register_chess(objects, tick)) {
                        Ok(ids) => Some(ids),
                        Err(e) => {
                            self.diagnostic("warn", "game.chess_assets", &e);
                            None
                        }
                    };
                    self.chess.ready = Some(Box::new(ChessCommand::Prepared {
                        board,
                        token,
                        ai_delay: self.bootstrap.config.world.chess_ai_delay_seconds,
                        ids,
                    }));
                }
                ChessEvent::Retire { ref ids, tick } => {
                    if self.visibility.retirements.len() + ids.len() > 65536 {
                        self.chess.event = Some(event);
                        break;
                    }
                    for &id in ids.iter() {
                        self.visibility.retirements.insert(id, tick);
                    }
                }
                ChessEvent::Notify {
                    board,
                    player,
                    message,
                } => {
                    if self.network_output.len() >= self.limits.messages {
                        self.chess.event = Some(event);
                        break;
                    }
                    self.send_chess(board, player, message)?;
                }
            }
        }
        Ok(())
    }

    fn prepare_chess(&self, token: u64) -> Job<Result<Vec<PreparedVisibilityObject>, String>> {
        let manifest = self.bootstrap.assets.clone();
        let generation = self.bootstrap.pack.generation.clone();
        let store = self.bootstrap.store.clone();
        Box::pin(async move {
            use bace_storage_codec::{PackKey, PackLookup};
            let ids = store
                .allocate_dynamic_ids(48)
                .await
                .map_err(|e| e.to_string())?;
            tokio::task::spawn_blocking(move || {
                let mut assets = crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                let templates = bace_simulation::chess_templates();
                let mut sources = BTreeMap::new();
                for class in templates {
                    if sources.contains_key(&class) {
                        continue;
                    }
                    let PackLookup::Record(row) = generation
                        .lookup(PackKey {
                            namespace: 1,
                            id: class.into(),
                        })
                        .map_err(|e| e.to_string())?
                    else {
                        return Err(format!("missing chess class {class}"));
                    };
                    let w: bace_content::WeenieV1 =
                        bace_content_tools::decode(row.bytes()).map_err(|e| e.to_string())?;
                    if w.weenie_type != 61 {
                        return Err(format!("chess class {class} is not GamePiece"));
                    }
                    sources.insert(class, w);
                }
                assets.prepare_visibility_sources(
                    ids.into_iter()
                        .zip(templates)
                        .map(|(id, class)| VisibilitySource {
                            entity: EntityId(id),
                            incarnation: token,
                            revision: generation.revision().max(1),
                            source: &sources[&class],
                            equipment: vec![],
                            missile_combat: false,
                        })
                        .collect(),
                )
            })
            .await
            .map_err(|e| e.to_string())?
        })
    }

    fn register_chess(
        &mut self,
        objects: Vec<PreparedVisibilityObject>,
        tick: u64,
    ) -> Result<[EntityId; 48], String> {
        if objects.len() != 48 || self.visibility.retirements.len() + 48 > 65536 {
            return Err("chess visibility capacity".into());
        }
        let mut ids = [EntityId(0); 48];
        for (i, obj) in objects.into_iter().enumerate() {
            if let Err(e) = obj.register(&mut self.visibility.service, tick) {
                for &id in &ids[..i] {
                    self.visibility.retirements.insert(id, tick);
                }
                return Err(format!("chess appearance registration: {e:?}"));
            }
            ids[i] = EntityId(obj.description.object_id);
        }
        Ok(ids)
    }
    fn send_chess(
        &mut self,
        board: EntityId,
        binding: CharacterBinding,
        notice: Notice,
    ) -> Result<(), String> {
        use bace_replication::InventoryProjection as P;
        let Some(replica) = self.players.replication(binding.actor) else {
            return Ok(());
        };
        let key = replica.key;
        if replica.binding != binding
            || self
                .sessions
                .get(&key)
                .is_none_or(|s| s.disconnected || s.terminated)
        {
            return Ok(());
        }
        let message = match notice {
            Notice::Join(side, _) => Msg::Joined(side),
            Notice::Start => Msg::Start(0),
            Notice::Move(code) => Msg::MoveResult(code),
            Notice::Opponent {
                color,
                player,
                from,
                to,
            } => Msg::OpponentTurn {
                color,
                player,
                from,
                to,
            },
            Notice::Stalemate(color, offered) => Msg::Stalemate { color, offered },
            Notice::Over(winner, _) => Msg::Over(winner),
        };
        let mut steps = vec![P::Simple(bace_wire::SimpleGameEvent::Chess(
            bace_wire::chess::ChessEvent {
                board: board.0,
                message,
            },
        ))];
        if let Notice::Join(_, true) = notice {
            steps.push(P::Simple(bace_wire::SimpleGameEvent::UseDone(0)));
        }
        if let Notice::Over(_, Some(stats)) = notice {
            self.online_saves
                .mark_dirty(binding.actor.0, self.last_elapsed)?;
            for (property, value) in [181, 182, 183, 184].into_iter().zip(stats) {
                if let Some(v) = value {
                    steps.push(P::PrivateProperty {
                        property,
                        value: bace_wire::PropertyValue::Int(v),
                    });
                }
            }
        }
        let batch = replica
            .events
            .project_inventory_with_actor(
                binding,
                &steps,
                &mut replica.item_properties,
                Some(&mut replica.properties),
                bace_wire::ObjectCodecLimits {
                    max_message_bytes: self.limits.message_bytes,
                    max_model_entries: 255,
                    max_children: 255,
                    max_restrictions: 1024,
                    max_motion_commands: 4096,
                    max_string_bytes: 4096,
                },
                bace_replication::BatchLimits {
                    max_messages: self.limits.messages,
                    max_bytes: self.limits.message_bytes,
                    max_message_bytes: self.limits.message_bytes,
                    max_string_bytes: 4096,
                },
            )
            .map_err(|e| format!("chess event: {e:?}"))?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(())
    }
}

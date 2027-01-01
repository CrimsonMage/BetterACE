//! The window belongs to one entered session. Keep its authority separate
//! from the appearance, which follows the ordinary character revision.
use super::*;
use crate::ui_saves::{barber_appearance, set_barber_appearance};
use bace_gameplay_api::{BarberAppearance, CharacterBinding};
use bace_replication::{BatchLimits, NpcPrivateEvent};
use bace_wire::{BarberFields, GameActionEnvelope, ObjectModel};
mod prepare;

#[derive(Default)]
pub(super) struct BarberRuntime {
    windows: BTreeMap<SessionKey, (CharacterBinding, BarberAppearance)>,
    // As with display titles, repeat visits can precede the next routine save.
    latest: BTreeMap<SessionKey, BarberAppearance>,
    // One cold asset job at a time. Every other request retains its original
    // ingress position and does not consume a window until accepted.
    job: Option<Cold>,
    ready: Option<(SessionKey, Prepared)>,
}
struct Cold {
    key: SessionKey,
    binding: CharacterBinding,
    context: ActionContext,
    job: Job<Result<Prepared, String>>,
}
struct Prepared {
    cut: BarberAppearance,
    model: ObjectModel,
    motion_changed: bool,
}

impl BarberRuntime {
    pub(super) fn busy(&self) -> bool {
        self.job.is_some() || self.ready.is_some()
    }
    pub(super) fn holds(&self, key: SessionKey) -> bool {
        self.job.as_ref().is_some_and(|j| j.key == key)
    }
    pub(super) fn reject(&mut self, key: SessionKey) {
        if self.ready.as_ref().is_some_and(|(k, _)| *k == key) {
            self.ready = None;
        }
    }
    pub(super) fn forget(&mut self, key: SessionKey) {
        self.windows.remove(&key);
        self.latest.remove(&key);
    }
    fn take_window(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
    ) -> Option<BarberAppearance> {
        self.windows
            .remove(&key)
            .filter(|(expected, _)| *expected == binding)
            .map(|(_, appearance)| appearance)
    }
}

impl GameRuntime {
    pub(in crate::game_runtime) fn start_barber(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
    ) -> Result<bool, String> {
        if self.players.binding_for(key) != Some(binding) || !self.players.entered(binding.actor) {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages
            || self.progression_ingress_blocked(key)
        {
            return Ok(false);
        }
        let current = self
            .progression
            .barber
            .latest
            .get(&key)
            .copied()
            .or_else(|| {
                self.online_saves
                    .baseline(binding.actor.0)
                    .and_then(|(p, _, _)| barber_appearance(p))
            });
        let Some(current) = current else {
            self.diagnostic(
                "warn",
                "game.barber_unavailable",
                "missing avatar appearance",
            );
            return Ok(true);
        };
        let fields = BarberFields {
            appearance: current.fields,
            bound: u32::from(matches!(current.motion, 0x0900020d | 0x0900020e)),
            reserved: 0,
        };
        let message = self
            .players
            .replication(binding.actor)
            .ok_or("barber replication unavailable")?
            .events
            .project_npc_event(
                binding,
                NpcPrivateEvent::Barber(fields),
                BatchLimits {
                    max_messages: 1,
                    max_bytes: 80,
                    max_message_bytes: self.limits.message_bytes,
                    max_string_bytes: 0,
                },
            )
            .map_err(|e| format!("barber opening projection {e:?}"))?;
        self.network_output.push_back(NetworkCommand::Send {
            key,
            queue: message.queue,
            bytes: message.bytes,
        });
        self.progression
            .barber
            .windows
            .insert(key, (binding, current));
        Ok(true)
    }

    pub(super) fn finish_barber(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        context: ActionContext,
        message: GameActionEnvelope<'_>,
    ) -> Result<ProgressionIngress, String> {
        if !self.progression.barber.windows.contains_key(&key) {
            return Ok(ProgressionIngress::Accepted);
        }
        if self.progression.barber.busy()
            || self.inventory_ingress_blocked(key)
            || self.progression.pending.len() >= self.limits.sessions
        {
            return Ok(ProgressionIngress::Blocked);
        }
        let Some(current) = self.progression.barber.take_window(key, binding) else {
            return Ok(ProgressionIngress::Accepted);
        };
        let Ok(fields) = BarberFields::decode_finish(message) else {
            return Ok(ProgressionIngress::Accepted);
        };
        let actor = binding.actor.0;
        let mut player = self
            .online_saves
            .baseline(actor)
            .ok_or("barber player missing")?
            .0
            .clone();
        set_barber_appearance(&mut player, current);
        let equipped = self.online_saves.equipped_inventory_baselines(actor);
        if equipped.len() > 64 {
            return Err("barber equipment capacity".into());
        }
        let equipment = equipped
            .iter()
            .map(|item| item.entity.state.clone())
            .collect();
        let assets = self
            .character_assets
            .clone()
            .ok_or("barber CharGen unavailable")?;
        let manifest = self.bootstrap.assets.clone();
        self.progression.barber.job = Some(Cold {
            key,
            binding,
            context,
            job: Box::pin(async move {
                tokio::task::spawn_blocking(move || {
                    prepare::prepare(manifest, assets, player, equipment, fields)
                })
                .await
                .map_err(|e| format!("barber worker {e}"))?
            }),
        });
        Ok(ProgressionIngress::Accepted)
    }

    pub(super) fn poll_barber(&mut self) -> Result<(), String> {
        if let Some(job) = &mut self.progression.barber.job {
            let Poll::Ready(result) = job
                .job
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
            else {
                return Ok(());
            };
            let key = job.key;
            let binding = job.binding;
            let context = job.context;
            self.progression.barber.job = None;
            if self.players.binding_for(key) != Some(binding) {
                return Ok(());
            }
            let prepared = match result {
                Ok(value) => value,
                Err(error) => {
                    self.diagnostic("warn", "game.barber_rejected", &error);
                    return Ok(());
                }
            };
            self.progression.pending.insert(
                key,
                Pending {
                    context,
                    phase: Phase::Queued,
                    action: Action::Ui(UiRequest::FinishBarber(prepared.cut)),
                },
            );
            self.progression.barber.ready = Some((key, prepared));
        }
        let Some((key, prepared)) = &self.progression.barber.ready else {
            return Ok(());
        };
        let key = *key;
        let pending = self
            .progression
            .pending
            .get(&key)
            .ok_or("missing barber action")?;
        if !matches!(pending.phase, Phase::BarberOutput) {
            return Ok(());
        }
        let actor = pending.context.actor;
        if self.network_output.len() >= self.limits.messages || !self.observer_room(1, 65536) {
            return Ok(());
        }
        let replica = self
            .players
            .replication(actor)
            .filter(|r| r.key == key)
            .ok_or("barber generation mismatch")?;
        let mut sequences = replica.properties.proposal_copy();
        let motion = prepared.motion_changed.then_some(prepared.cut.motion);
        let (private, appearance) =
            bace_replication::project_barber_change(actor, &prepared.model, motion, &mut sequences)
                .map_err(|e| format!("barber change projection {e:?}"))?;
        if !self.visibility.service.replace_barber_model(
            key,
            actor,
            &prepared.model,
            prepared.cut.fields[13],
            prepared.cut.motion,
        )? {
            return Ok(());
        }
        replica.properties = sequences;
        let mut messages = Vec::with_capacity(2);
        if let Some(message) = private {
            messages.push((message.queue, message.bytes));
        }
        messages.push((appearance.queue, appearance.bytes.clone()));
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch { key, messages });
        self.progression.barber.latest.insert(key, prepared.cut);
        self.retain_observer_messages(vec![(actor, vec![appearance])])?;
        self.progression.barber.ready = None;
        self.progression.pending.remove(&key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_gameplay_api::SessionId;
    use bace_types::{AccountId, EntityId};

    #[test]
    fn barber_window_is_one_shot_and_does_not_survive_reselection() {
        let mut runtime = BarberRuntime::default();
        let key = SessionKey {
            id: 1,
            generation: 9,
        };
        let binding = CharacterBinding {
            actor: EntityId(1),
            account: AccountId(2),
            session: SessionId(9),
        };
        let old = BarberAppearance {
            fields: [1; 14],
            motion: 9,
        };
        runtime.windows.insert(key, (binding, old));
        assert!(
            runtime
                .take_window(
                    SessionKey {
                        generation: 10,
                        ..key
                    },
                    binding
                )
                .is_none()
        );
        assert_eq!(runtime.take_window(key, binding), Some(old));
        assert!(runtime.take_window(key, binding).is_none());
        runtime.windows.insert(key, (binding, old));
        assert!(
            runtime
                .take_window(
                    key,
                    CharacterBinding {
                        actor: EntityId(3),
                        ..binding
                    }
                )
                .is_none()
        );
        runtime.windows.insert(key, (binding, old));
        runtime.latest.insert(key, old);
        runtime.forget(key);
        assert!(runtime.take_window(key, binding).is_none());
        assert!(runtime.latest.is_empty());
    }
}

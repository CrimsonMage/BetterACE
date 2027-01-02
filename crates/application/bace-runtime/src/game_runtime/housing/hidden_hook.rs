//! Prepare the mounted object from the canonical item source, never a
//! client-specified child. Only the simulation owner can redirect activation.
use super::*;
use crate::server_magic_assets::{ServerMagicAssets, ServerMagicWork};
use bace_replication::{BatchLimits, InventoryProjection as P, ReplicationMessage};
use bace_wire::{CombatEffect, SimpleGameEvent};

pub(super) async fn prepare(
    home: &source::Source,
    hook: bace_simulation::HouseContainer,
    panel: &containers::Panel,
    manifest: crate::region_activation::RegionAssetManifest,
) -> Result<HousingInteraction, String> {
    let [child] = panel.children.as_slice() else {
        return Err("hook does not have a single mounted item".into());
    };
    let revision = child.item.entity.mutation_revision;
    let item = EntityId(child.item.entity.object_id);
    if !HousingInteraction::hook_emotes_bounded(&child.item.entity.state) {
        return Err("hook emote capacity".into());
    }
    let source = Arc::new(child.item.entity.state.clone());
    let mansion = home.house_type == bace_wire::HouseType::Mansion;
    let generation = home.generation.clone();
    tokio::task::spawn_blocking(move || {
        let requirements = Arc::new(crate::player_assets::prepare_item_activation_requirements(
            &source,
        )?);
        let mut spells = Vec::new();
        if source.weenie_type == 64 {
            let ids: std::collections::BTreeSet<u32> = source
                .properties
                .emotes
                .iter()
                .filter(|e| matches!(e.category, 7 | 12 | 13 | 22 | 23 | 32))
                // Multi-cast sets cannot pass simulation admission. Their
                // unsupported spells must not prevent a refusal branch.
                .filter(|e| e.actions.iter().filter(|a| a.r#type == 19).count() == 1)
                .flat_map(|e| &e.actions)
                .filter(|a| a.r#type == 19)
                .filter_map(|a| a.spell_id)
                .filter_map(|id| u32::try_from(id).ok())
                .collect();
            if ids.len() > 8 {
                return Err("hook spell capacity".into());
            }
            if !ids.is_empty() {
                let mut assets = ServerMagicAssets::open(&manifest)?;
                for spell in ids {
                    let prepared = assets.prepare(&ServerMagicWork {
                        token: 1,
                        actor: hook.id,
                        source_revision: revision,
                        source: source.clone(),
                        generation: generation.clone(),
                        spell,
                        instant: true,
                        motion: None,
                    })?;
                    if prepared.spell.projectile.is_some() {
                        return Err("unsupported hooked projectile".into());
                    }
                    spells.push(prepared.spell.definition);
                }
            }
        }
        Ok(HousingInteraction::HiddenHook {
            hook,
            item,
            revision,
            source,
            requirements,
            mansion,
            spells: spells.into(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

impl GameRuntime {
    pub(super) fn publish_hidden_hook(&mut self, work: &mut Pending) -> Result<bool, String> {
        let Some(prepared) = work.prepared.as_ref() else {
            return Err("missing hook source".into());
        };
        let HousingInteraction::HiddenHook {
            hook,
            item,
            revision,
            source,
            ..
        } = &prepared.entry.interaction
        else {
            return Err("invalid hook result".into());
        };
        if self.sessions.get(&work.key).is_none_or(|s| {
            s.terminated
                || s.disconnected
                || s.loading
                    .as_ref()
                    .is_none_or(|l| l.loaded.binding != work.binding)
        }) {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages || !self.observer_room(1, 4096) {
            return Ok(false);
        }
        // poll_world lends the region owner to an asynchronous job. Wait for
        // its return before rechecking custody, without consuming the result.
        if self.world.is_none() && self.world_job.is_some() {
            return Ok(false);
        }
        if !self.visibility.service.knows(work.key, hook.id)
            || self
                .world
                .as_ref()
                .is_none_or(|w| !w.regions.mounted_item_current(hook.id, *item, *revision))
        {
            work.phase = work.reject("mounted source no longer visible".into());
            return Ok(false);
        }
        let Phase::Hook {
            index,
            target_style,
            cursor,
            due,
            ..
        } = &mut work.phase
        else {
            return Err("invalid hook phase".into());
        };
        let Some(index) = *index else {
            // ACE Book.ActOnUse responds with the book GUID, independent of
            // the hook GUID used as the original Use target.
            match work.mode {
                Mode::Container(_, false, Some(read)) => {
                    if let Some(page) = read.page {
                        self.read_book_page(work.key, *item, source, page)?;
                    } else {
                        self.read_book(work.key, *item, source, false)?;
                    }
                }
                Mode::Container(_, false, None) => {
                    self.read_book(work.key, *item, source, true)?;
                    let state = &prepared.entry.registration.state;
                    self.housing.books.insert(
                        work.key.id,
                        books::Mounted {
                            binding: work.binding,
                            hook: hook.id,
                            item: *item,
                            revision: *revision,
                            house: state.house,
                            generation: state.generation,
                        },
                    );
                }
                _ => return Err("unexpected mounted book action".into()),
            }
            return Ok(true);
        };
        self.housing.books.remove(&work.key.id);
        let actions = &source
            .properties
            .emotes
            .get(index)
            .ok_or("invalid hook selection")?
            .actions;
        let max = self.limits.message_bytes;
        while let Some(action) = actions.get(*cursor) {
            let deadline = due.get_or_insert_with(|| {
                self.last_elapsed
                    .saturating_add(std::time::Duration::from_secs_f32(action.delay))
            });
            if self.last_elapsed < *deadline {
                return Ok(false);
            }
            let projected = match action.r#type {
                52 => {
                    // EmoteManager.ForceMotion addresses the activator. Use
                    // its canonical counters once for both player and peers.
                    let replica = self
                        .players
                        .replication(work.binding.actor)
                        .filter(|r| r.binding == work.binding && r.key == work.key)
                        .ok_or("missing hook activator")?;
                    let message = crate::game_runtime::inventory::project_force_motion(
                        bace_simulation::InventoryMotion {
                            actor: work.binding.actor,
                            style: target_style.ok_or("missing hook target stance")?,
                            command: action.motion,
                        },
                        &mut replica.properties,
                        &mut crate::game_runtime::inventory::output::batch_limits(max),
                    )?;
                    self.network_output
                        .push_back(NetworkCommand::SendOrderedBatch {
                            key: work.key,
                            messages: vec![(message.queue, message.bytes.clone())],
                        });
                    self.retain_observer_messages(vec![(work.binding.actor, vec![message])])?;
                    None
                }
                5 => {
                    let command = action.motion.ok_or("missing hook motion")? as u16;
                    let view = bace_wire::MovementDescription {
                        autonomous: false,
                        motion_flags: 0,
                        current_style: 0x3d,
                        body: bace_wire::MotionBody::State {
                            state: bace_wire::InterpretedMotion {
                                forward_command: Some(command),
                                ..Default::default()
                            },
                            sticky_object: None,
                        },
                    };
                    Some(
                        self.visibility
                            .service
                            .project_object_motion(hook.id, &view)
                            .map_err(|e| format!("mounted motion: {e:?}"))?,
                    )
                }
                9 => Some(ReplicationMessage {
                    queue: 10,
                    bytes: CombatEffect::Sound {
                        object_id: hook.id.0,
                        sound_id: action.sound.ok_or("missing hook sound")?,
                        volume: 1.,
                    }
                    .encode(1024, max)
                    .map_err(|e| e.to_string())?,
                }),
                13 | 18 => {
                    let bytes = bace_wire::ChatMessage::System {
                        text: action.message.as_deref().ok_or("missing hook text")?,
                        chat_type: bace_wire::ChatMessageType::Broadcast as u32,
                    }
                    .encode()
                    .map_err(|e| e.to_string())?;
                    self.network_output
                        .push_back(NetworkCommand::SendOrderedBatch {
                            key: work.key,
                            messages: vec![(9, bytes)],
                        });
                    None
                }
                // The authoritative simulation already executed this spell or stamp.
                19 | 22 => None,
                _ => return Err("unhandled hook emote".into()),
            };
            if let Some(message) = projected {
                self.retain_observer_messages(vec![(hook.id, vec![message])])?;
            }
            *cursor += 1;
            *due = None;
            if self.network_output.len() >= self.limits.messages || !self.observer_room(1, 4096) {
                return Ok(false);
            }
        }
        let replica = self
            .players
            .replication(work.binding.actor)
            .ok_or("hook owner missing")?;
        let output = replica
            .events
            .project_inventory(
                work.binding,
                &[P::Simple(SimpleGameEvent::UseDone(0))],
                &mut replica.item_properties,
                bace_wire::ObjectCodecLimits {
                    max_message_bytes: max,
                    max_model_entries: 255,
                    max_children: 128,
                    max_restrictions: 1024,
                    max_motion_commands: 32,
                    max_string_bytes: 1024,
                },
                BatchLimits {
                    max_messages: 1,
                    max_bytes: max,
                    max_message_bytes: max,
                    max_string_bytes: 1024,
                },
            )
            .map_err(|e| format!("hook completion: {e:?}"))?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key: work.key,
                messages: output
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(true)
    }
}

//! Publish only accepted snapshot state using the canonical session counters.
use super::*;
use bace_simulation::Command;
impl GameRuntime {
    pub(super) fn poll_durability(&mut self, elapsed: Duration, unix: u64) -> Result<(), String> {
        self.online_saves.poll_writes(self.limits.work_per_poll)?;
        self.online_saves
            .poll_item_identities(&self.bootstrap.store)?;
        if let Some(outcome) = ready(&mut self.resolution) {
            self.online_saves.accept_resolution(outcome)?;
        }
        if self.resolution.is_none()
            && let Some(request) = self.online_saves.resolution_request()
        {
            let store = self.bootstrap.store.clone();
            self.resolution = Some(Box::pin(async move { request.resolve(&store).await }));
        }
        if self.unexpected_snapshot.is_some() {
            return Err("unrelated player snapshot retained".into());
        }
        for _ in 0..self.limits.work_per_poll {
            let Ok(outcome) = self.simulation.player_snapshot_outcomes().try_recv() else {
                break;
            };
            if let Some(key) = self.entry_snapshots.remove(&outcome.correlation) {
                let session = self
                    .sessions
                    .get_mut(&key)
                    .ok_or("snapshot player missing")?;
                match outcome.result {
                    Ok(snapshot) => {
                        let loading = session.loading.as_mut().ok_or("snapshot loading missing")?;
                        if snapshot.binding() != loading.loaded.binding
                            || snapshot.identity() != Some(loading.loaded.identity)
                        {
                            return Err("entry snapshot identity mismatch".into());
                        }
                        loading.snapshot = Some(snapshot);
                        loading.phase = lifecycle::Phase::Entry;
                    }
                    Err(error) => session.failure = Some(format!("entry snapshot: {error:?}")),
                }
            } else if self.staff_owns_capture(&outcome) {
                self.accept_staff_capture(outcome, unix)?;
            } else if self.allegiance.service.owns_capture(&outcome) {
                self.allegiance
                    .service
                    .accept_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "allegiance snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.progression.service.owns_capture(&outcome) {
                self.progression
                    .service
                    .accept_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "skill snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.portals.service.owns_capture(&outcome) {
                self.portals
                    .service
                    .accept_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "portal snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.deaths.owns_capture(&outcome) {
                if let Err(outcome) = self.deaths.accept_capture(outcome, unix) {
                    self.unexpected_snapshot = Some(outcome);
                    return Err("unmatched player death capture retained".into());
                }
            } else if self.pve_deaths.owns_capture(&outcome) {
                if let Err(outcome) = self.accept_pve_capture(outcome, unix) {
                    self.unexpected_snapshot = Some(outcome);
                    return Err("unmatched PVE death capture retained".into());
                }
            } else if self.pets.service.owns_capture(&outcome) {
                if let Err(outcome) = self.pets.service.accept_capture(outcome, unix) {
                    self.unexpected_snapshot = Some(outcome);
                    return Err("unmatched pet capture retained".into());
                }
            } else if self.pets.owns_capture(&outcome) {
                if let Err(outcome) = self.pets.accept_capture(outcome) {
                    self.unexpected_snapshot = Some(outcome);
                    return Err("unmatched pet Use capture retained".into());
                }
            } else if self.housing.owns_capture(&outcome) {
                self.housing.accept_capture(outcome, unix)?;
            } else if self.vendors.buy_owns_capture(&outcome) {
                if let Err(outcome) = self.vendors.accept_buy_capture(outcome, unix) {
                    self.unexpected_snapshot = Some(outcome);
                    return Err("unmatched vendor Buy capture retained".into());
                }
            } else if self.skill_devices.owns_capture(&outcome) {
                self.skill_devices
                    .accept_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "device snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.attribute_transfers.owns_capture(&outcome) {
                self.attribute_transfers
                    .accept_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "attribute transfer snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.recalls.owns_capture(&outcome) {
                self.recalls
                    .accept_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "recall snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.crafting.owns_capture(&outcome) {
                self.crafting
                    .accept_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "crafting snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.healing_kits.owns_capture(&outcome) {
                self.healing_kits
                    .accept_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "healing-kit snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.mana_stones.owns_capture(&outcome) {
                self.mana_stones
                    .accept_capture(outcome)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "mana-stone snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.inventory_owns_capture(&outcome) {
                self.accept_inventory_capture(outcome, unix)
                    .map_err(|outcome| {
                        self.unexpected_snapshot = Some(outcome);
                        "inventory snapshot correlation mismatch".to_owned()
                    })?;
            } else if self.magic_owns_capture(&outcome) {
                self.accept_magic_capture(outcome, unix)?;
            } else if self.npc_owns_capture(&outcome) {
                self.accept_npc_capture(outcome, unix).map_err(|outcome| {
                    self.unexpected_snapshot = Some(outcome);
                    "NPC snapshot correlation mismatch".to_owned()
                })?;
            } else if !self.online_saves.owns_capture(outcome.correlation) {
                self.unexpected_snapshot = Some(outcome);
                return Err("unrelated snapshot outcome retained".into());
            } else if let Err((error, outcome)) =
                self.online_saves.accept_capture(outcome, elapsed, unix)
            {
                // A capture owned by this controller may defer on valuable holds;
                // it retains dirty age. Only truly unrelated tokens are retained.
                if outcome.result.is_ok() {
                    self.unexpected_snapshot = Some(outcome);
                    return Err(error);
                }
            }
        }
        self.online_saves.submit_due(
            &self.saves.handle,
            elapsed,
            self.draining,
            self.limits.work_per_poll,
        )?;
        Ok(())
    }

    // A write may have waited longer than the capture interval. Let logout
    // claim the now-free baseline before another capture can reserve it.
    // Blocked detachments still get normal save service on this same turn.
    pub(super) fn refill_routine_captures(&mut self, elapsed: Duration) -> Result<(), String> {
        if self.unexpected_snapshot.is_some() {
            return Ok(());
        }
        let input = self.simulation.input();
        for _ in 0..self
            .limits
            .work_per_poll
            .min(self.online_saves.routine_capture_limit())
        {
            let token = self.token()?;
            if !self
                .online_saves
                .request_capture(&input, token, elapsed, self.draining)?
            {
                break;
            }
        }
        Ok(())
    }
    pub(super) fn request_entry_snapshot(&mut self, key: SessionKey) -> Result<(), String> {
        if self.entry_snapshots.len() >= self.limits.loading
            || self.entry_snapshots.values().any(|pending| *pending == key)
        {
            return Ok(());
        }
        let binding = self.sessions[&key]
            .loading
            .as_ref()
            .ok_or("snapshot loading missing")?
            .loaded
            .binding;
        let correlation = self.token()?;
        let request = bace_simulation::PlayerSnapshotRequest {
            correlation,
            binding,
            operation: None,
        };
        match self
            .simulation
            .input()
            .try_submit(Command::PlayerSnapshot(request))
        {
            Ok(()) => {
                self.entry_snapshots.insert(correlation, key);
            }
            Err(std::sync::mpsc::TrySendError::Full(_)) => {}
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                return Err("entry snapshot ingress closed".into());
            }
        }
        Ok(())
    }
    pub(super) fn prepare_entry(&mut self, key: SessionKey, unix: u64) -> Result<(), String> {
        if !self.players.network_ready() {
            return Ok(());
        }
        let loading = self
            .sessions
            .get_mut(&key)
            .ok_or("entry session missing")?
            .loading
            .as_mut()
            .ok_or("entry loading missing")?;
        let physics = loading
            .snapshot
            .as_ref()
            .ok_or("entry snapshot missing")?
            .entry_physics();
        if !physics.grounded() || physics.velocity() != bace_geometry::Vec3::ZERO {
            let tick = loading.snapshot.as_ref().expect("entry snapshot").tick();
            loading.first_settle_tick.get_or_insert(tick);
            if loading.settle_attempts >= 300 {
                loading.phase = lifecycle::Phase::EntryFailed;
                return Err(format!(
                    "entry physics did not settle after 300 accepted snapshots: first tick {:?}, last tick {}, grounded {}, position {:?}, velocity {:?}, saved PlayerStatus {:?}",
                    loading.first_settle_tick,
                    tick,
                    physics.grounded(),
                    physics.position(),
                    physics.velocity(),
                    loading
                        .loaded
                        .player
                        .player
                        .entity
                        .state
                        .properties
                        .ints
                        .iter()
                        .find(|property| property.id == 134)
                        .map(|property| property.value)
                ));
            }
            loading.settle_attempts += 1;
            loading.snapshot = None;
            loading.phase = lifecycle::Phase::Snapshot;
            return Ok(());
        }
        let loading = self.sessions[&key]
            .loading
            .as_ref()
            .ok_or("entry loading missing")?;
        let snapshot = loading.snapshot.as_ref().ok_or("entry snapshot missing")?;
        let source = &loading.loaded.player;
        let saved = crate::player_saves::freeze_player_snapshot(source, snapshot, unix)
            .map_err(|e| e.to_string())?;
        let appearance = loading
            .appearance
            .as_ref()
            .ok_or("entry appearance missing")?;
        let setup_id = saved
            .player
            .entity
            .state
            .properties
            .data_ids
            .iter()
            .find(|p| p.id == 1)
            .ok_or("entry setup id missing")?
            .value;
        let setup = appearance
            .setups
            .get(&setup_id)
            .ok_or("entry verified setup missing")?;
        let replica = self
            .players
            .replication(loading.loaded.binding.actor)
            .ok_or("entry sequence owner missing")?;
        let actor_state = crate::player_entry::prepare_player_entry_state(
            &saved,
            snapshot,
            loading.receipt.ok_or("entry login receipt missing")?,
            &replica.properties,
            setup,
        )?;
        let item_sequences = replica
            .item_properties
            .iter()
            .map(|(id, s)| (id.0, crate::player_entry::physics_sequences(s)))
            .collect();
        let items: Vec<_> = loading
            .loaded
            .inventory
            .iter()
            .map(|i| crate::player_entry::EntryInventoryItem {
                entity: &i.entity,
                placement: &i.placement,
            })
            .collect();
        let friends = bace_wire::FriendsUpdate {
            kind: bace_wire::FriendsUpdateKind::Full,
            friends: snapshot
                .entry_friends()
                .iter()
                .map(|f| bace_wire::FriendEntry {
                    object_id: f.character.0,
                    online: f.online,
                    name: f.name.clone(),
                })
                .collect(),
        };
        let character = loading
            .character_assets
            .as_ref()
            .ok_or("entry character assets missing")?;
        let assets = appearance.borrowed(character.char_gen());
        let spell_table = loading
            .spell_table
            .as_ref()
            .ok_or("entry spell definitions missing")?;
        let enchantments = snapshot
            .enchantments()
            .ok_or("entry registry missing")?
            .entries()
            .iter()
            .map(|entry| {
                crate::enchantment_saves::prepare_enchantment_projection(
                    entry,
                    crate::player_assets::player_enchantment_definition(
                        entry.spell,
                        spell_table,
                        &self.assets.spell_rows,
                    ),
                )
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let entry =
            crate::player_entry::prepare_player_entry(crate::player_entry::PlayerEntryInput {
                saved: &saved,
                items: &items,
                enchantments: &enchantments,
                friends,
                actor_state,
                item_sequences: &item_sequences,
                missile_combat: false,
                plussed: loading.loaded.is_plussed
                    || (self.assets.policy.override_character_permissions
                        && self.sessions[&key].account.access_level as u8 > 1),
                assets: &assets,
            })?;
        let contracts = self.assets.contract_catalog.login(
            &saved,
            u32::try_from(unix / 1000).map_err(|_| "entry contract clock overflow")?,
        )?;
        self.register_player_visibility(
            key,
            saved.player.entity.mutation_revision,
            snapshot.tick(),
            &entry,
        )?;
        self.players.queue_prepared_entry_with_contracts(
            key,
            &entry,
            &contracts,
            entry_limits(self.limits.message_bytes),
        )?;
        // This phase means queued, not entered; the exact trusted receipt still
        // gates UI and network world-state acceptance.
        self.sessions
            .get_mut(&key)
            .expect("session")
            .loading
            .as_mut()
            .expect("loading")
            .phase = lifecycle::Phase::QueuedEntry;
        Ok(())
    }
}
pub(super) fn entry_limits(bytes: usize) -> bace_replication::LoginProjectionLimits {
    bace_replication::LoginProjectionLimits {
        batch: bace_replication::BatchLimits {
            max_messages: 4096,
            max_bytes: bytes,
            max_message_bytes: bytes,
            max_string_bytes: 4096,
        },
        description: bace_wire::PlayerDescriptionLimits {
            max_table_entries: 4096,
            max_string_bytes: 4096,
            max_gameplay_options_bytes: 1024 * 1024,
            max_message_bytes: bytes,
        },
        objects: bace_wire::ObjectCodecLimits {
            max_message_bytes: bytes,
            max_model_entries: 255,
            max_children: 128,
            max_restrictions: 1024,
            max_motion_commands: 32,
            max_string_bytes: 4096,
        },
        social: bace_wire::SocialCodecLimits {
            max_message_bytes: bytes,
            max_entries: 1024,
            max_filters: 1024,
            max_string_bytes: 4096,
        },
        max_titles: 4096,
        max_container_items: 1024,
    }
}

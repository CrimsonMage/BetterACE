//! Synthetic admission setup, outside the paced gameplay interval.
use super::*;
use metrics::Latency;
use std::ops::Range;

const ADMISSION_BATCH: usize = 20;
const ACADEMIES: [u16; 12] = [
    0x8602, 0x7202, 0x7203, 0x7204, 0x7302, 0x7303, 0x8702, 0x8703, 0x8d02, 0x8d03, 0x8d04, 0x8e02,
];

#[derive(Default)]
struct AdmissionTiming {
    layout: Duration,
    create_accounts: Duration,
    authenticate: Duration,
    seed_character: Duration,
    create_reply: Latency,
    world_ready: Latency,
    select_to_entered: Latency,
}

impl Load {
    pub(super) async fn admit_players(&mut self, players: usize, color: u32) {
        let admissions = Instant::now();
        let layout = if players > 100 {
            let runtime = &self.runtime;
            let assets = runtime.bootstrap.assets.clone();
            let generation = runtime.bootstrap.pack.generation.clone();
            let avatar = runtime.sessions[&self.control_key]
                .loading
                .as_ref()
                .unwrap()
                .loaded
                .player
                .player
                .entity
                .state
                .clone();
            let prepare = tokio::task::spawn_blocking(move || {
                layout::CombatLayout::prepare(&assets, &generation, &avatar)
            });
            Some(self.during(prepare).await.unwrap().unwrap())
        } else {
            None
        };
        let mut timing = AdmissionTiming {
            layout: admissions.elapsed(),
            ..AdmissionTiming::default()
        };
        let hash = PasswordService::new(1)
            .unwrap()
            .hash(b"synthetic-password")
            .unwrap();
        let store = self.runtime.bootstrap.store.clone();
        let overlap = setting("BACE_STRESS_OVERLAP_ADMISSION", 0, 0..=1) == 1;
        eprintln!(
            "mixed_load admission_setup wave={ADMISSION_BATCH} overlap_auth_and_creation={overlap}"
        );
        for first in (0..players).step_by(ADMISSION_BATCH) {
            let end = (first + ADMISSION_BATCH).min(players);
            let accounts_started = Instant::now();
            for index in first..end {
                let account = store.create(NewAccount {
                    name: AccountName::parse(&account_name(index)).unwrap(),
                    password_hash: hash.clone(),
                });
                assert!(matches!(
                    self.during(account).await.unwrap(),
                    CreateAccountOutcome::Created(_)
                ));
            }
            timing.create_accounts += accounts_started.elapsed();
            for index in first..end {
                let seat = layout
                    .as_ref()
                    .filter(|_| index.is_multiple_of(4))
                    .and_then(|layout| layout.seat(index / 4));
                let (position, assigned_encounter) = if let Some((position, encounter)) = seat {
                    self.metrics
                        .assigned_combat_targets
                        .insert(encounter.authored);
                    (position, Some(encounter))
                } else {
                    if layout.is_some() && index.is_multiple_of(4) {
                        self.metrics.combat_fallbacks += 1;
                    }
                    (spawn_position(index), None)
                };
                self.peers.push(Peer::new(
                    &self.runtime,
                    index,
                    account_name(index),
                    position,
                    assigned_encounter,
                ));
            }
            self.admit_wave(first..end, color, &store, overlap, &mut timing)
                .await;
            eprintln!(
                "mixed_load admitted={end}/{players} wall_ms={}",
                admissions.elapsed().as_millis()
            );
        }
        eprintln!(
            concat!(
                "mixed_load admission_timing layout_ms={} create_accounts_ms={} auth_and_dat_ms={} ",
                "fixture_seed_sql_ms={} create_reply_p95_ms={:?} world_ready_p95_ms={:?} ",
                "select_to_entered_p95_ms={:?}"
            ),
            timing.layout.as_millis(),
            timing.create_accounts.as_millis(),
            timing.authenticate.as_millis(),
            timing.seed_character.as_millis(),
            timing.create_reply.p95_ms(),
            timing.world_ready.p95_ms(),
            timing.select_to_entered.p95_ms(),
        );
    }

    async fn admit_wave(
        &mut self,
        range: Range<usize>,
        color: u32,
        store: &bace_db_sqlite::SqliteStore,
        overlap: bool,
        timing: &mut AdmissionTiming,
    ) {
        let started = Instant::now();
        let deadline = started + Duration::from_secs(120);
        let mut negotiated = false;
        loop {
            self.pump();
            for peer in &mut self.peers[range.clone()] {
                advance_handshake(&self.runtime, peer);
            }
            if !negotiated && self.peers[range.clone()].iter().all(Peer::dat_complete) {
                negotiated = true;
                timing.authenticate += started.elapsed();
                eprintln!(
                    "mixed_load auth_dat_completed={} wave_ms={}",
                    range.end,
                    started.elapsed().as_millis()
                );
            }
            // In the default setup, finish the handshake wave before occupying
            // the shared player I/O owner with character creation or loading.
            if negotiated || overlap {
                for index in range.clone() {
                    self.advance_entry(index, color, store, timing).await;
                }
            }
            self.consume_entered_output();
            if self.peers[range.clone()]
                .iter()
                .all(|peer| peer.phase == Phase::Active)
            {
                break;
            }
            if Instant::now() >= deadline {
                for peer in self.peers[range]
                    .iter()
                    .filter(|peer| peer.phase != Phase::Active)
                {
                    eprintln!(
                        "mixed_load admission peer={} phase={:?} phase_ms={} session={:?} failure={:?}",
                        peer.name,
                        peer.phase,
                        peer.changed.elapsed().as_millis(),
                        peer.key,
                        peer.key.and_then(|key| self.runtime.player_failure(key))
                    );
                }
                panic!("mixed workload admission timed out");
            }
            self.wait_turn().await;
        }
    }

    async fn advance_entry(
        &mut self,
        index: usize,
        color: u32,
        store: &bace_db_sqlite::SqliteStore,
        timing: &mut AdmissionTiming,
    ) {
        let peer = &mut self.peers[index];
        match peer.phase {
            Phase::Provision => {
                let name: String = [index / 676, index / 26 % 26, index % 26]
                    .into_iter()
                    .map(|digit| char::from(b'A' + digit as u8))
                    .collect();
                let create = creation_message(&peer.name, color, &format!("Load{name}"));
                let key = peer.key();
                peer.client.send_message(&self.runtime, key, &create);
                peer.change(Phase::Create);
            }
            Phase::Create if peer.wire(9, Op::CharacterCreateResponse) => {
                timing.create_reply.record(peer.changed.elapsed());
                let seeded_at = Instant::now();
                let account = self.runtime.sessions[&peer.key()].account.id.0;
                let roster = self
                    .during(store.players_for_account(account))
                    .await
                    .unwrap();
                assert_eq!(
                    roster.len(),
                    1,
                    "durable creation for {}",
                    self.peers[index].name
                );
                let actor = EntityId(roster[0].object_id);
                let position = self.peers[index].start_position.clone();
                self.metrics
                    .regions
                    .insert((position.obj_cell_id >> 16) as u16);
                let seed = EntrySeed {
                    position,
                    // Strength comes from the private retail combat profile.
                    strength: index.is_multiple_of(4).then_some(200),
                };
                self.during(seed_character(store, actor, seed)).await;
                timing.seed_character += seeded_at.elapsed();
                let peer = &mut self.peers[index];
                peer.actor = actor;
                peer.send(&self.runtime, Op::CharacterEnterWorldRequest);
                peer.change(Phase::Ready);
            }
            Phase::Ready if peer.wire(9, Op::CharacterEnterWorldServerReady) => {
                timing.world_ready.record(peer.changed.elapsed());
                peer.select(&self.runtime);
            }
            Phase::Enter => {
                let waited = peer.changed.elapsed();
                if peer.activate(&mut self.runtime) {
                    timing.select_to_entered.record(waited);
                }
            }
            _ => {}
        }
    }

    fn consume_entered_output(&mut self) {
        for peer in &mut self.peers {
            if peer.phase == Phase::Active {
                check_admission_peer(&self.runtime, peer);
                peer.observe_golems(&self.runtime);
                peer.client.messages.clear();
            }
        }
    }
}

impl Peer {
    fn dat_complete(&self) -> bool {
        !matches!(self.phase, Phase::Authenticate | Phase::Dat | Phase::DatEnd)
    }
}

fn account_name(index: usize) -> String {
    format!("ld{index:05}")
}

fn advance_handshake(runtime: &GameRuntime, peer: &mut Peer) {
    if peer.phase == Phase::Authenticate
        && let Some((&key, session)) = runtime
            .sessions
            .iter()
            .find(|(_, session)| session.account.name.as_str() == peer.name)
    {
        if let Some(fixed) = peer.key {
            assert_eq!(key, fixed, "authentication generation for {}", peer.name);
        } else {
            peer.key = Some(key);
            peer.client.bind(key);
        }
        if session.connected {
            // Roster and interrogation can already be in the receive queue.
            peer.phase = Phase::Dat;
            peer.changed = Instant::now();
        }
    }
    check_admission_peer(runtime, peer);
    if peer.phase == Phase::Dat && peer.wire(5, Op::DDD_Interrogation) {
        let key = peer.key();
        peer.client
            .send_message_on_queue(runtime, key, 5, &current_ddd_response(runtime));
        peer.change(Phase::DatEnd);
    }
    if peer.phase == Phase::DatEnd
        && runtime.dat.as_ref().unwrap().ready_for_world(peer.key())
        && peer.client.messages.iter().any(|message| {
            message.queue == 5 && bace_wire::DddControl::decode_end(&message.bytes).is_ok()
        })
    {
        peer.change(Phase::Provision);
    }
}

fn check_admission_peer(runtime: &GameRuntime, peer: &Peer) {
    if let Some(key) = peer.key {
        assert!(
            runtime
                .sessions
                .get(&key)
                .is_some_and(|session| !session.terminated && !session.disconnected),
            "admission peer {} lost session {key:?} during {:?}",
            peer.name,
            peer.phase
        );
        if let Some(failure) = runtime.player_failure(key) {
            panic!(
                "admission peer {} during {:?}: {failure}",
                peer.name, peer.phase
            );
        }
    }
}

fn spawn_position(index: usize) -> bace_content::Position {
    let landblock = ACADEMIES[(index / 4) % ACADEMIES.len()];
    // The accepted Academy source repeats these encounter and hall cells in
    // the training copies. Combat cohorts face the creature's authored anchor.
    let (cell, x, y, z, w, rz) = match index % 8 {
        0 | 4 => (
            0x026c,
            71.2,
            -11.2541,
            0.005,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ),
        1 | 5 => (
            0x01b1,
            17.563957,
            -26.91046,
            0.0049999985,
            0.33563367,
            0.9419926,
        ),
        2 => (
            0x01b0,
            23.137793,
            -18.617662,
            0.004999995,
            0.7144212,
            0.6997159,
        ),
        3 => (
            0x01ad,
            12.505326,
            -33.108047,
            0.0049999864,
            0.33563367,
            0.9419926,
        ),
        6 => (
            0x01b0,
            21.779484,
            -21.745802,
            0.004999995,
            0.2190069,
            0.9757233,
        ),
        _ => (0x01b6, 22.99762, -40.01252, 0.351095, 1.0, 0.0),
    };
    bace_content::Position {
        obj_cell_id: (u32::from(landblock) << 16) | cell,
        position_x: x,
        position_y: y,
        position_z: z,
        rotation_w: w,
        rotation_x: 0.0,
        rotation_y: 0.0,
        rotation_z: rz,
    }
}

async fn seed_character(store: &bace_db_sqlite::SqliteStore, actor: EntityId, seed: EntrySeed) {
    let stored = store.load(actor.0).await.unwrap().unwrap();
    let lease = store.character_lease(actor.0).await.unwrap().unwrap();
    assert_eq!(lease.state, bace_persistence::OwnershipState::Offline);
    let mut player = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&stored.bytes).unwrap();
    let properties = &mut player.player.entity.state.properties;
    crate::game_inventory::set(&mut properties.positions, 1, seed.position);
    if let Some(strength) = seed.strength {
        properties
            .attributes
            .iter_mut()
            .find(|attribute| attribute.id == 1)
            .expect("starter Strength")
            .value
            .init_level = strength;
    }
    player.player.entity.mutation_revision += 1;
    let snapshot = bace_persistence::SaveSnapshot {
        object_id: actor.0,
        mutation_revision: player.player.entity.mutation_revision,
        expected_version: stored.persisted_version,
        bytes: player.encode().unwrap(),
    };
    for attempt in 0.. {
        match store.save_offline(lease, &snapshot).await {
            Err(bace_db_sqlite::StoreError::Sql(sqlx::Error::Database(error)))
                if attempt < 5 && error.code().as_deref() == Some("5") =>
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            result => {
                result.unwrap();
                break;
            }
        }
    }
}

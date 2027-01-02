//! Bounded cold rent scans use the fair save lane and exact ownership leases.
use super::*;
use bace_persistence::{HouseMaintenanceSnapshot, OwnershipState};

pub(super) struct Maintenance {
    cursor: u32,
    pub(super) next_scan: Duration,
    page: Option<Job<Result<Vec<HouseMaintenanceSnapshot>, String>>>,
    due: VecDeque<HouseMaintenanceSnapshot>,
    work: Option<Offline>,
}

enum Offline {
    Prepare(Job<Result<Option<HousingOperation>, String>>),
    Submit(HousingOperation, tokio::time::Instant),
    Waiting(HousingOperation, Job<Result<OperationOutcome, SaveFailure>>),
    Notify(EntityId, Box<HousingCommand>),
    AwaitEviction(EntityId, u64),
    RevealHooks(EntityId),
    Held(&'static str),
}

impl Maintenance {
    pub fn new() -> Self {
        Self {
            cursor: 0,
            next_scan: Duration::ZERO,
            page: None,
            due: VecDeque::new(),
            work: None,
        }
    }

    pub fn has_pending(&self) -> bool {
        self.work.is_some()
    }
}

impl GameRuntime {
    pub(super) fn poll_house_maintenance(&mut self, unix: u64) -> Result<(), String> {
        let now = i64::try_from(unix / 1000).map_err(|_| "housing maintenance clock")?;
        if let Some(work) = self.housing.maintenance.work.take() {
            let next = match work {
                Offline::Prepare(mut work) => match poll_job(&mut work) {
                    None => Some(Offline::Prepare(work)),
                    Some(Ok(Some(operation))) => {
                        Some(Offline::Submit(operation, tokio::time::Instant::now()))
                    }
                    Some(Ok(None)) => None,
                    Some(Err(error)) => return Err(error),
                },
                Offline::Submit(op, after) if tokio::time::Instant::now() >= after => {
                    match self.saves.handle.try_housing_operation(&op) {
                        Ok(ticket) => Some(Offline::Waiting(op, Box::pin(await_save(ticket)))),
                        Err(SaveSubmitError::Full) => Some(Offline::Submit(op, after)),
                        Err(error) => {
                            self.housing.maintenance.work = Some(Offline::Submit(op, after));
                            return Err(format!("housing maintenance save admission: {error}"));
                        }
                    }
                }
                Offline::Waiting(op, mut job) => match poll_job(&mut job) {
                    None => Some(Offline::Waiting(op, job)),
                    Some(Ok(receipt)) => {
                        if let Err(error) = save::committed(&op, &receipt) {
                            self.housing.maintenance.work = Some(Offline::Submit(
                                op,
                                tokio::time::Instant::now() + Duration::from_secs(2),
                            ));
                            return Err(error);
                        }
                        op.ownership.owner.is_none().then(|| {
                            let house = EntityId(op.ownership.house);
                            let action = HousingAction::Evict {
                                house,
                                generation: op.ownership.generation,
                            };
                            Offline::Notify(
                                house,
                                Box::new(HousingCommand {
                                    correlation: 0,
                                    action,
                                }),
                            )
                        })
                    }
                    Some(Err(SaveFailure::Storage {
                        uncertain: false, ..
                    })) => {
                        // A login or another committed house change may win the
                        // fence. The next bounded pass reads the new before-image.
                        None
                    }
                    Some(Err(error)) => {
                        self.housing.maintenance.work = Some(Offline::Submit(
                            op,
                            tokio::time::Instant::now() + Duration::from_secs(2),
                        ));
                        return Err(format!("housing maintenance write retained: {error}"));
                    }
                },
                // Keep the committed generation and command across queue
                // backpressure. Never repeat the durable rent write.
                Offline::Notify(house, mut command) => {
                    if command.correlation == 0 {
                        match self.token() {
                            Ok(token) => command.correlation = token,
                            Err(error) => {
                                self.housing.maintenance.work =
                                    Some(Offline::Notify(house, command));
                                return Err(error);
                            }
                        }
                    }
                    let expected = command.correlation;
                    match self
                        .simulation
                        .input()
                        .try_submit(Command::Housing(command))
                    {
                        Ok(()) => Some(Offline::AwaitEviction(house, expected)),
                        Err(TrySendError::Full(Command::Housing(command))) => {
                            Some(Offline::Notify(house, command))
                        }
                        Err(TrySendError::Full(_)) => {
                            Some(Offline::Held("offline eviction command mismatch"))
                        }
                        Err(TrySendError::Disconnected(_)) => {
                            Some(Offline::Held("offline eviction simulation disconnected"))
                        }
                    }
                }
                Offline::AwaitEviction(house, expected) => {
                    use std::sync::mpsc::TryRecvError;
                    match self.simulation.housing_outcomes().try_recv() {
                        Ok(outcome)
                            if outcome.correlation == expected
                                && matches!(outcome.result, Ok(HousingDecision::Finished)) =>
                        {
                            Some(Offline::RevealHooks(house))
                        }
                        Ok(_) => Some(Offline::Held("unexpected offline eviction outcome")),
                        Err(TryRecvError::Empty) => Some(Offline::AwaitEviction(house, expected)),
                        Err(TryRecvError::Disconnected) => {
                            Some(Offline::Held("offline eviction result channel closed"))
                        }
                    }
                }
                Offline::RevealHooks(house) if self.world.is_none() && self.world_job.is_some() => {
                    Some(Offline::RevealHooks(house))
                }
                Offline::RevealHooks(house) => {
                    if let Err(error) = self.apply_hook_visibility(house, true) {
                        self.housing.maintenance.work = Some(Offline::RevealHooks(house));
                        return Err(error);
                    }
                    None
                }
                other => Some(other),
            };
            self.housing.maintenance.work = next;
            if let Some(Offline::Held(reason)) = self.housing.maintenance.work {
                return Err(reason.into());
            }
            return Ok(());
        }
        let maintenance = &mut self.housing.maintenance;
        if self.draining {
            maintenance.page = None;
            maintenance.due.clear();
            return Ok(());
        }
        if self
            .bootstrap
            .save_pressure
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Ok(());
        }
        if let Some(mut job) = maintenance.page.take() {
            match poll_job(&mut job) {
                None => maintenance.page = Some(job),
                Some(Err(error)) => {
                    maintenance.next_scan =
                        self.last_elapsed.saturating_add(Duration::from_secs(5));
                    return Err(error);
                }
                Some(Ok(page)) => {
                    maintenance.cursor = page.last().map_or(0, |row| row.aggregate.object_id);
                    maintenance.next_scan = self.last_elapsed.saturating_add(if page.is_empty() {
                        Duration::from_secs(30)
                    } else {
                        Duration::from_millis(250)
                    });
                    maintenance.due = page.into();
                }
            }
            return Ok(());
        }
        if let Some(row) = maintenance.due.pop_front() {
            let Some(owner) = row.owner else {
                return Ok(());
            };
            let house =
                HouseSaveV3::decode_migrate(&row.aggregate.bytes).map_err(|e| e.to_string())?;
            if now <= house.rent_due_at {
                return Ok(());
            }
            match owner.state {
                OwnershipState::Offline => {
                    let store = self.bootstrap.store.clone();
                    let generation = self.bootstrap.pack.generation.clone();
                    maintenance.work = Some(Offline::Prepare(Box::pin(prepare(
                        store, generation, row, house, owner, now,
                    ))));
                }
                OwnershipState::Online => {
                    let actor = EntityId(owner.character_id);
                    if let Some(replica) = self.players.replication(actor)
                        && let Some((_, _, accepted)) = self.online_saves.baseline(actor.0)
                        && owner == accepted
                    {
                        let (key, binding) = (replica.key, replica.binding);
                        self.begin_housing(
                            key,
                            binding,
                            0,
                            Mode::Due(EntityId(row.aggregate.object_id)),
                        );
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        if self.last_elapsed >= maintenance.next_scan {
            let store = self.bootstrap.store.clone();
            let cursor = maintenance.cursor;
            maintenance.page = Some(Box::pin(async move {
                store
                    .house_maintenance_page(cursor, 16)
                    .await
                    .map_err(|e| e.to_string())
            }));
        }
        Ok(())
    }
}

async fn prepare(
    store: bace_db_sqlite::SqliteStore,
    generation: Arc<bace_storage_codec::PackGeneration>,
    row: HouseMaintenanceSnapshot,
    mut house: HouseSaveV3,
    lease: bace_persistence::CharacterLease,
    now: i64,
) -> Result<Option<HousingOperation>, String> {
    let source = save::load_source(generation, EntityId(row.aggregate.object_id), false).await?;
    if house.house_id != source.house_id {
        return Err("offline housing source mismatch".into());
    }
    let stored = store
        .load(lease.character_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("offline house owner is missing")?;
    let player = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&stored.bytes)
        .map_err(|e| e.to_string())?;
    let allegiance = store
        .load_allegiance_nodes(&[lease.character_id])
        .await
        .map_err(|e| e.to_string())?;
    let allegiance = allegiance
        .first()
        .map(|node| bace_storage_codec::AllegianceNodeV1::decode(&node.bytes))
        .transpose()
        .map_err(|e| e.to_string())?;
    let level = source::int(&player.player.entity.state, 25).max(1) as u32;
    let requirements_met = level >= source.rules.minimum_level
        && (!source.rules.requires_monarch
            || allegiance
                .as_ref()
                .is_some_and(|node| node.monarch == lease.character_id))
        && allegiance.as_ref().map_or(0, |node| node.rank) >= source.rules.minimum_rank;
    house.maintenance_free = source.maintenance_free;
    crate::game_housing::prepare_offline_rent(crate::game_housing::OfflineRentInput {
        house,
        house_version: row.aggregate.persisted_version,
        player,
        player_version: stored.persisted_version,
        lease,
        interval_seconds: source.interval(),
        now,
        rent_enabled: true,
        requirements_met,
        apartment: source.rules.apartment,
        rent_supplement: Some(source.rent_supplement()),
    })
    .map_err(|e| e.to_string())
}

//! Retained inventory actions across owner proposal, immutable save, owner
//! receipt and canonical reliable output admission.
mod books;
mod carried;
mod cold;
mod equipment;
mod equipment_output;
mod exchange;
pub(super) use equipment_output::project_force_motion;
pub(super) use exchange::{Sources as TransferSources, unwield};
pub(super) mod output;
mod physical;
mod popups;
mod registration;
#[cfg(test)]
mod tests;
use super::*;
use crate::inventory_service::{InventoryCompletion, InventoryService, InventoryWork};
use bace_gameplay_api::{ActionContext, CharacterBinding, InventoryRejection, InventoryRequest};
use bace_simulation::{
    Command, InventoryCommand, InventoryCommandKind, InventoryDecision, InventoryOutcome,
    InventoryPreparedRequest,
};
use bace_transport::ReceivedMessage;
use bace_types::EntityId;
use std::sync::mpsc::TrySendError;

/// Immutable avatar DAT preparation depends only on these authored references,
/// scale and the accepted content generation. Retaining one decoded closure
/// bounds the extra heap cost to one avatar, rather than one copy per player.
/// The generation revision and portal digest prevent reuse after publication.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AvatarKey {
    generation: u64,
    portal_sha256: String,
    setup: u32,
    motions: u32,
    maneuvers: u32,
    scale_bits: u32,
}
impl AvatarKey {
    fn from_source(
        source: &bace_content::WeenieV1,
        generation: u64,
        portal_sha256: &str,
    ) -> Result<Self, String> {
        let did = |id| {
            source
                .properties
                .data_ids
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
                .ok_or("missing avatar DAT reference".to_owned())
        };
        let scale = source
            .properties
            .floats
            .iter()
            .find(|p| p.id == 39)
            .map_or(1.0, |p| p.value) as f32;
        Ok(Self {
            generation,
            portal_sha256: portal_sha256.to_owned(),
            setup: did(1)?,
            motions: did(2)?,
            maneuvers: did(4)?,
            scale_bits: scale.to_bits(),
        })
    }
}

pub(super) enum InventoryIngress {
    Accepted,
    Blocked,
    Unsupported,
}
struct Pending {
    key: SessionKey,
    // Keep the original source and ordered request after submission, including
    // while a fresh split item is the focus of a prepared equipment action.
    action: InventoryRequest,
    sequence: u32,
    item: EntityId,
    rejection: Option<InventoryRejection>,
    binding: CharacterBinding,
    correlation: u64,
    request: Option<Box<InventoryCommand>>,
    prepared: Option<cold::Prepared>,
    saving: bool,
    sources_registered: bool,
    inspection: Option<Box<bace_simulation::InventoryInspection>>,
    motions: VecDeque<bace_simulation::InventoryMotion>,
    completion: Option<InventoryCompletion>,
}
const MAX_PARALLEL_INVENTORY_LANES: usize = 16;

fn inventory_lane_budget(sessions: usize, occupied: usize) -> usize {
    (sessions.div_ceil(100).max(1) * 4)
        .min(MAX_PARALLEL_INVENTORY_LANES)
        .saturating_sub(occupied)
}

#[derive(Clone, Copy)]
struct EquipmentIntent {
    ground: bool,
    key: SessionKey,
    binding: CharacterBinding,
    context: ActionContext,
    request: InventoryRequest,
}

#[derive(Clone, Copy)]
enum LaneOwner {
    World,
    Equipment(usize),
}

#[derive(Default)]
struct InventoryLane {
    service: InventoryService,
    pending: Option<Pending>,
    cold: Option<Job<Result<cold::Prepared, String>>>,
    unexpected: Option<Box<InventoryOutcome>>,
    unexpected_completion: Option<InventoryCompletion>,
    equipment: Option<equipment::EquipmentRuntime>,
}

impl InventoryLane {
    fn has_pending(&self) -> bool {
        self.pending.is_some()
            || self.cold.is_some()
            || self.service.requires_drain()
            || self.unexpected.is_some()
            || self.unexpected_completion.is_some()
    }

    fn contains(&self, key: SessionKey) -> bool {
        self.pending.as_ref().is_some_and(|p| p.key == key)
    }

    fn owns_outcome(&self, outcome: &InventoryOutcome) -> bool {
        self.service.owns_response(outcome.correlation)
            || self
                .pending
                .as_ref()
                .is_some_and(|p| p.correlation == outcome.correlation && p.request.is_none())
    }
}

pub(super) struct InventoryRuntime {
    popups: BTreeMap<(Duration, u64), popups::Popup>,
    writing: Option<Box<books::Writing>>,
    exchange: exchange::Runtime,
    world: InventoryLane,
    equipment_lanes: [Option<Box<InventoryLane>>; MAX_PARALLEL_INVENTORY_LANES],
    equipment_queue: VecDeque<EquipmentIntent>,
    carried: carried::CarriedMoves,
    unexpected: Option<Box<InventoryOutcome>>,
    failures: BTreeMap<SessionKey, String>,
    avatar_dat: Option<(AvatarKey, Arc<crate::player_assets::PreparedAvatarDat>)>,
}

impl InventoryRuntime {
    pub(super) fn new() -> Self {
        Self {
            world: InventoryLane::default(),
            popups: BTreeMap::new(),
            exchange: Default::default(),
            writing: None,
            equipment_lanes: Default::default(),
            equipment_queue: VecDeque::new(),
            carried: Default::default(),
            unexpected: None,
            failures: BTreeMap::new(),
            avatar_dat: None,
        }
    }

    fn lanes(&self) -> impl Iterator<Item = (LaneOwner, &InventoryLane)> {
        std::iter::once((LaneOwner::World, &self.world)).chain(
            self.equipment_lanes
                .iter()
                .enumerate()
                .filter_map(|(index, lane)| Some((LaneOwner::Equipment(index), lane.as_deref()?))),
        )
    }

    pub(super) fn has_pending(&self) -> bool {
        self.carried.has_pending()
            || !self.popups.is_empty()
            || self.exchange.active()
            || self.writing.is_some()
            || !self.equipment_queue.is_empty()
            || self.unexpected.is_some()
            || self.lanes().any(|(_, lane)| lane.has_pending())
    }

    #[cfg(test)]
    pub(super) fn action_active(&self, key: SessionKey) -> bool {
        self.carried.contains_active(key) || self.lanes().any(|(_, lane)| lane.contains(key))
    }

    #[cfg(test)]
    pub(super) fn cached_avatar_dat(
        &self,
    ) -> Option<&Arc<crate::player_assets::PreparedAvatarDat>> {
        self.avatar_dat.as_ref().map(|(_, dat)| dat)
    }
}

impl GameRuntime {
    fn with_inventory_lane<T>(
        &mut self,
        owner: LaneOwner,
        run: impl FnOnce(&mut Self, &mut InventoryLane) -> T,
    ) -> T {
        match owner {
            LaneOwner::World => {
                let mut lane = std::mem::take(&mut self.inventory.world);
                let result = run(self, &mut lane);
                self.inventory.world = lane;
                result
            }
            LaneOwner::Equipment(index) => {
                let mut lane = self.inventory.equipment_lanes[index]
                    .take()
                    .expect("active equipment owner");
                let result = run(self, &mut lane);
                if lane.has_pending() {
                    self.inventory.equipment_lanes[index] = Some(lane);
                }
                result
            }
        }
    }

    pub fn inventory_failure(&self, key: SessionKey) -> Option<&str> {
        self.inventory
            .failures
            .get(&key)
            .map(String::as_str)
            .or_else(|| self.inventory.carried.failure(key))
            .or_else(|| {
                self.inventory
                    .lanes()
                    .find(|(_, lane)| lane.contains(key))?
                    .1
                    .service
                    .blocked()
            })
    }

    pub(super) fn inventory_ingress_blocked(&self, key: SessionKey) -> bool {
        self.inventory.carried.contains(key)
            || self.inventory.exchange.contains(key)
            || self
                .inventory
                .writing
                .as_ref()
                .is_some_and(|w| w.key == key)
            || self.inventory.lanes().any(|(_, lane)| lane.contains(key))
            || self
                .inventory
                .equipment_queue
                .iter()
                .any(|intent| intent.key == key)
    }

    pub(super) fn retry_inventory(&mut self, key: SessionKey) -> bool {
        if self.inventory.carried.contains(key) {
            return self.inventory.carried.retry(key);
        }
        let owner = self
            .inventory
            .lanes()
            .find(|(_, lane)| lane.contains(key))
            .map(|(owner, _)| owner);
        let Some(owner) = owner else {
            return false;
        };
        self.with_inventory_lane(owner, |runtime, lane| {
            if lane
                .equipment
                .as_mut()
                .is_some_and(|gear| gear.failure.take().is_some())
            {
                runtime.inventory.failures.remove(&key);
                true
            } else if lane.service.blocked().is_some() {
                lane.service.retry();
                true
            } else {
                false
            }
        })
    }
    pub(super) fn forget_inventory_session(&mut self, key: SessionKey) -> Result<(), String> {
        if self.inventory_ingress_blocked(key) {
            return Err("inventory remains pending during logout".into());
        }
        self.inventory.failures.remove(&key);
        Ok(())
    }
    pub(super) fn handle_inventory_message(
        &mut self,
        key: SessionKey,
        message: &ReceivedMessage,
    ) -> Result<InventoryIngress, String> {
        let Some(opcode) = message.bytes.get(..4) else {
            return Ok(InventoryIngress::Unsupported);
        };
        if u32::from_le_bytes(opcode.try_into().expect("four bytes"))
            != bace_wire::opcode::GameMessageOpcode::GameAction.0
        {
            return Ok(InventoryIngress::Unsupported);
        }
        let Some(session) = self.sessions.get(&key) else {
            return Ok(InventoryIngress::Blocked);
        };
        let Some(loading) = &session.loading else {
            return Ok(InventoryIngress::Unsupported);
        };
        let binding = loading.loaded.binding;
        let context = ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence: message.sequence,
        };
        let decoded = match bace_session::decode_inventory(
            bace_session::SessionState::WorldConnected,
            context,
            &message.bytes,
            self.limits.message_bytes,
        ) {
            Ok(value) => value,
            Err(bace_session::DispatchError::UnsupportedAction(_)) => {
                return Ok(InventoryIngress::Unsupported);
            }
            Err(error) => return Err(format!("malformed inventory request: {error:?}")),
        };
        // The GameAction payload counter is distinct from the ordered message
        // sequence. ACE reads it but does not use it to authorize actions.
        // Characters has one cursor shared with other gameplay actions, whose
        // contexts use the ordered message sequence. Mixing the two counters
        // rejects valid retail inventory requests after unrelated actions.
        if self.inventory_ingress_blocked(key) {
            return Ok(InventoryIngress::Blocked);
        }
        if !self.players.entered(binding.actor) || session.terminated || session.disconnected {
            return Ok(InventoryIngress::Blocked);
        }
        if binding.account != session.account.id || binding.session.0 != key.generation {
            return Err("inventory authenticated binding mismatch".into());
        }
        let item = item_id(decoded.request);
        let source_row = self
            .online_saves
            .inventory_baseline(binding.actor.0, item.0);
        let split = matches!(
            decoded.request,
            InventoryRequest::SplitToContainer { .. }
                | InventoryRequest::SplitToWorld { .. }
                | InventoryRequest::SplitToWield { .. }
        );
        let missing_wield_source = matches!(decoded.request, InventoryRequest::SplitToWield { .. })
            && source_row.is_none();
        let ground =
            source_row.is_none() && matches!(decoded.request, InventoryRequest::Equip { .. });
        let unknown_ground = ground && !self.visibility.service.knows_ground_item(key, item);
        if missing_wield_source
            || unknown_ground
            || ((split || ground) && self.online_saves.inventory_count(binding.actor.0) >= 1023)
        {
            // Rejections retain output on the world lane. Never replace a
            // different player's in-flight physical request.
            if self.inventory.world.has_pending() || self.inventory.unexpected.is_some() {
                return Ok(InventoryIngress::Blocked);
            }
            self.reject_inventory_ingress(
                key,
                binding,
                context.sequence,
                decoded.request,
                if missing_wield_source {
                    "split-to-wield source missing"
                } else if unknown_ground {
                    "ground equipment source not visible"
                } else {
                    "player inventory snapshot capacity"
                }
                .into(),
            );
            return Ok(InventoryIngress::Accepted);
        }
        let equipped_source = source_row.is_some_and(|source| {
            matches!(source.placement, bace_storage_codec::ItemPlacementV2::Contained {
                equipped, ..
            } if equipped != 0)
        });
        if matches!(
            decoded.request,
            InventoryRequest::Equip { .. } | InventoryRequest::SplitToWield { .. }
        ) || equipped_source && matches!(decoded.request, InventoryRequest::Move { .. })
        {
            if self.inventory.equipment_queue.len() >= self.limits.sessions {
                return Ok(InventoryIngress::Blocked);
            }
            self.inventory.failures.remove(&key);
            self.inventory.equipment_queue.push_back(EquipmentIntent {
                ground,
                key,
                binding,
                context,
                request: decoded.request,
            });
            return Ok(InventoryIngress::Accepted);
        }
        let source = cold::owned_source(binding.actor, decoded.request, |id| {
            self.online_saves
                .inventory_baseline(binding.actor.0, id)
                .map(|row| (&row.entity.state, &row.placement))
        });
        let carried = source.is_ok() && matches!(decoded.request, InventoryRequest::Move { .. });
        if (carried && self.inventory.carried.queue_full(self.limits.sessions))
            || (!carried
                && (self.inventory.world.has_pending() || self.inventory.unexpected.is_some()))
        {
            return Ok(InventoryIngress::Blocked);
        }
        if let InventoryRequest::Move {
            item,
            container,
            placement,
        } = decoded.request
        {
            self.diagnostic(
                "info",
                "game.inventory_move_request",
                &format!(
                    "session {} generation {}: item {:#010x} to container {:#010x} slot {placement}, route {}",
                    key.id,
                    key.generation,
                    item.0,
                    container.0,
                    if source.is_ok() { "carried" } else { "inspection" }
                ),
            );
        }
        if carried {
            self.inventory.carried.enqueue(
                carried::CarriedIntent {
                    key,
                    binding,
                    context,
                    request: decoded.request,
                    accepted_at: self.last_elapsed,
                },
                self.limits.sessions,
            )?;
            self.inventory.failures.remove(&key);
            return Ok(InventoryIngress::Accepted);
        }
        if source.is_err()
            || matches!(
                decoded.request,
                InventoryRequest::Drop { .. } | InventoryRequest::SplitToWorld { .. }
            )
        {
            let correlation = self.token()?;
            self.inventory.world.pending = Some(Pending {
                key,
                item,
                action: decoded.request,
                sequence: context.sequence,
                rejection: None,
                binding,
                correlation,
                request: Some(Box::new(InventoryCommand {
                    correlation,
                    kind: InventoryCommandKind::InspectLive {
                        context,
                        request: decoded.request,
                    },
                })),
                prepared: None,
                saving: false,
                sources_registered: false,
                inspection: None,
                motions: VecDeque::new(),
                completion: None,
            });
            return Ok(InventoryIngress::Accepted);
        }
        let source = matches!(decoded.request, InventoryRequest::SplitToContainer { .. })
            .then(|| source.expect("owned source checked").clone());
        let correlation = self.token()?;
        let authority = cold::authority(binding.actor);
        let request = InventoryPreparedRequest {
            context,
            request: decoded.request,
            authority,
            split: None,
            drop: None,
        };
        let split = source.is_some();
        let prepared = (!split).then(cold::Prepared::ordinary);
        let command = (!split).then(|| {
            Box::new(InventoryCommand {
                correlation,
                kind: InventoryCommandKind::ProposeOwned(Box::new(request)),
            })
        });
        if let Some(source) = source {
            let store = self.bootstrap.store.clone();
            let generation = self.bootstrap.pack.generation.clone();
            let manifest = self.bootstrap.assets.clone();
            self.inventory.world.cold = Some(Box::pin(cold::prepare_split(
                store,
                generation,
                manifest,
                context,
                decoded.request,
                source,
            )));
        }
        self.inventory.failures.remove(&key);
        self.inventory.world.pending = Some(Pending {
            key,
            item,
            action: decoded.request,
            sequence: context.sequence,
            rejection: None,
            binding,
            correlation,
            request: command,
            prepared,
            saving: false,
            sources_registered: false,
            inspection: None,
            motions: VecDeque::new(),
            completion: None,
        });
        Ok(InventoryIngress::Accepted)
    }
    fn reject_inventory_ingress(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        sequence: u32,
        request: InventoryRequest,
        reason: String,
    ) {
        self.inventory.failures.insert(key, reason);
        self.inventory.world.pending = Some(Pending {
            key,
            item: item_id(request),
            action: request,
            sequence,
            rejection: Some(InventoryRejection::InvalidState),
            binding,
            correlation: 0,
            request: None,
            prepared: None,
            saving: false,
            sources_registered: false,
            inspection: None,
            motions: VecDeque::new(),
            completion: None,
        });
    }
    pub(super) fn poll_inventory(&mut self) -> Result<(), String> {
        self.poll_pickup_popups()?;
        let received = self.poll_inventory_outcomes();
        let world = self.with_inventory_lane(LaneOwner::World, Self::poll_inventory_lane);
        let carried = self.poll_carried_inventory();
        let equipment = self.poll_equipment_lanes();
        received
            .and(world)
            .and(carried)
            .and(equipment)
            .and(self.poll_exchange())
            .and(self.poll_writing())
    }

    fn poll_equipment_lanes(&mut self) -> Result<(), String> {
        let mut first_error = None;
        let occupied = self.inventory.equipment_lanes.iter().flatten().count();
        let mut admissions = inventory_lane_budget(self.sessions.len(), occupied);
        for index in 0..MAX_PARALLEL_INVENTORY_LANES {
            if admissions != 0
                && self.inventory.equipment_lanes[index].is_none()
                && let Some(intent) = self.inventory.equipment_queue.front().copied()
            {
                let correlation = self.token()?;
                self.inventory.equipment_lanes[index] =
                    Some(Box::new(equipment::new_lane(intent, correlation)));
                self.inventory.equipment_queue.pop_front();
                admissions -= 1;
                self.diagnostic(
                    "info",
                    "game.equip_request",
                    &format!(
                        "session {} generation {}: {:?}",
                        intent.key.id, intent.key.generation, intent.request
                    ),
                );
            }
            if self.inventory.equipment_lanes[index].is_some() {
                let result =
                    self.with_inventory_lane(LaneOwner::Equipment(index), |runtime, lane| {
                        let equipment = runtime.poll_inventory_equipment(lane);
                        let work = runtime.poll_inventory_lane(lane);
                        equipment.and(work)
                    });
                if let Err(error) = result {
                    first_error.get_or_insert(error);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn poll_inventory_outcomes(&mut self) -> Result<(), String> {
        if self.inventory.unexpected.is_some() {
            return Err("uncorrelated inventory outcome retained".into());
        }
        let mut first_error = None;
        for _ in 0..self.limits.work_per_poll {
            if self
                .inventory
                .world
                .pending
                .as_ref()
                .is_some_and(|p| p.motions.len() >= 8)
            {
                break;
            }
            let Ok(outcome) = self.simulation.inventory_outcomes().try_recv() else {
                break;
            };
            if let Some(w) = self.inventory.writing.as_mut()
                && w.accepts(&outcome)
            {
                w.receive(outcome);
                continue;
            }
            if self.inventory.exchange.route(&outcome) {
                continue;
            }
            let outcome = match self
                .inventory
                .carried
                .route_outcome(outcome, self.bootstrap.world_owner.epoch())
            {
                Ok(()) => continue,
                Err(value) => value,
            };
            let owner = self
                .inventory
                .lanes()
                .find(|(_, lane)| lane.owns_outcome(&outcome))
                .map(|(owner, _)| owner);
            let Some(owner) = owner else {
                self.inventory.unexpected = Some(Box::new(outcome));
                return Err("uncorrelated inventory proposal retained".into());
            };
            if let Err(error) = self.with_inventory_lane(owner, |runtime, lane| {
                runtime.accept_inventory_outcome(lane, outcome)
            }) {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn accept_inventory_outcome(
        &mut self,
        lane: &mut InventoryLane,
        outcome: InventoryOutcome,
    ) -> Result<(), String> {
        let outcome = match lane.service.accept_outcome(outcome) {
            Ok(()) => return Ok(()),
            Err(value) => *value,
        };
        let retry_token = if matches!(outcome.result, Err(InventoryRejection::StaleSnapshot)) {
            Some(self.token()?)
        } else {
            None
        };
        // A late response to inspection or motion must never turn a saving
        // operation back into a rejection and release its session early.
        let Some(pending) = lane.pending.as_mut().filter(|p| {
            p.correlation == outcome.correlation
                && !p.saving
                && p.rejection.is_none()
                && p.request.is_none()
                && p.inspection.is_none()
                && lane.cold.is_none()
        }) else {
            lane.unexpected = Some(Box::new(outcome));
            return Err("uncorrelated inventory proposal retained".into());
        };
        match outcome.result {
            Ok(InventoryDecision::Inspected(evidence))
                if evidence.request == pending.action
                    && evidence.context.actor == pending.binding.actor
                    && evidence.context.account == pending.binding.account
                    && evidence.context.session == pending.binding.session
                    && evidence.context.sequence == pending.sequence
                    && pending.prepared.is_none() =>
            {
                pending.inspection = Some(evidence);
            }
            Ok(InventoryDecision::GroundWieldReady(proof)) => {
                lane.equipment
                    .as_mut()
                    .ok_or("missing ground equipment lane")?
                    .accept_pickup(pending, proof)?;
            }
            Ok(InventoryDecision::MotionStarted) => {}
            Ok(InventoryDecision::Motion(motion)) if motion.actor == pending.binding.actor => {
                pending.motions.push_back(motion);
            }
            Ok(InventoryDecision::Proposed(operation))
                if operation.binding == pending.binding
                    && operation.request == pending.action
                    && pending.prepared.as_ref().is_some_and(|prepared| {
                        operation
                            .ticket
                            .proposal
                            .validate_transfer_quantities(
                                pending.action,
                                prepared.fresh.as_ref().map(|stack| stack.item.id),
                            )
                            .is_ok()
                    }) =>
            {
                let prepared = pending
                    .prepared
                    .as_mut()
                    .ok_or("inventory proposal missing cold inputs")?;
                let work = InventoryWork {
                    binding: pending.binding,
                    storage_views: operation
                        .storage_fence
                        .into_iter()
                        .map(|view| bace_persistence::StorageViewFence {
                            actor: view.binding.actor.0,
                            house: view.container.house.0,
                            generation: view.access_generation,
                            purpose: if view.staff_access {
                                bace_persistence::StorageViewPurpose::StaffStorage {
                                    account: view.binding.account.0,
                                }
                            } else {
                                bace_persistence::StorageViewPurpose::Storage
                            },
                        })
                        .collect(),
                    operation: *operation,
                    fresh: prepared.fresh.take(),
                    external: std::mem::take(&mut prepared.external),
                    world_epoch: self.bootstrap.world_owner.epoch(),
                };
                if let Err(work) = lane.service.stage(work) {
                    // Never lose a successfully reserved proposal on adapter failure.
                    prepared.fresh = work.fresh;
                    prepared.external = work.external;
                    lane.unexpected = Some(Box::new(InventoryOutcome {
                        correlation: outcome.correlation,
                        result: Ok(InventoryDecision::Proposed(Box::new(work.operation))),
                    }));
                    return Err(
                        "inventory service staging rejected; exact proposal retained".into(),
                    );
                }
                pending.saving = true;
            }
            Err(error) => {
                if error == InventoryRejection::StaleSnapshot
                    && let Some(attempt) = lane.equipment.as_mut().and_then(|gear| {
                        gear.restart_stale(pending, retry_token.expect("stale token"))
                    })
                {
                    let detail = format!(
                        "session {} generation {} item {:#010x}: recapturing accepted player revision (attempt {attempt}/2)",
                        pending.key.id, pending.key.generation, pending.item.0
                    );
                    self.diagnostic("info", "game.equipment_snapshot_stale", &detail);
                    return Ok(());
                }
                self.inventory
                    .failures
                    .insert(pending.key, format!("inventory rejected: {error:?}"));
                pending.rejection = Some(error);
            }
            Ok(result) => {
                lane.unexpected = Some(Box::new(InventoryOutcome {
                    correlation: outcome.correlation,
                    result: Ok(result),
                }));
                return Err("unexpected inventory proposal response retained".into());
            }
        }
        Ok(())
    }

    fn poll_inventory_lane(&mut self, lane: &mut InventoryLane) -> Result<(), String> {
        if lane.unexpected.is_some() || lane.unexpected_completion.is_some() {
            return Err("uncorrelated lane inventory outcome retained".into());
        }
        if let Some(done) = ready(&mut lane.cold) {
            let pending = lane
                .pending
                .as_mut()
                .ok_or("inventory cold completion has no owner")?;
            match done {
                Ok(mut prepared) => {
                    if let Some(dat) = prepared.equipment_dat.as_ref()
                        && let Some(key) = lane
                            .equipment
                            .as_ref()
                            .and_then(equipment::EquipmentRuntime::avatar_key)
                    {
                        self.inventory.avatar_dat = Some((key.clone(), dat.clone()));
                    }
                    if let Some(fresh) = prepared.fresh.as_ref() {
                        pending.item = fresh.item.id;
                    }
                    let request = prepared
                        .request
                        .take()
                        .ok_or("cold split request missing")?;
                    pending.request = Some(Box::new(InventoryCommand {
                        correlation: pending.correlation,
                        kind: request,
                    }));
                    pending.prepared = Some(prepared);
                }
                Err(error) => {
                    self.inventory.failures.insert(pending.key, error);
                    pending.rejection = Some(InventoryRejection::InvalidState);
                }
            }
        }
        if lane.cold.is_none()
            && lane
                .pending
                .as_ref()
                .is_some_and(|p| p.inspection.is_some())
            && self.world.is_some()
        {
            let p = lane.pending.as_ref().expect("inspected operation");
            let actor = self
                .online_saves
                .baseline(p.binding.actor.0)
                .ok_or("inventory actor baseline missing")?
                .0
                .player
                .entity
                .state
                .clone();
            let evidence = p.inspection.as_ref().expect("inspected operation");
            let mut metadata = BTreeMap::new();
            let mut owned = std::collections::BTreeSet::new();
            for item in &evidence.rows {
                if let Some(saved) = self
                    .online_saves
                    .inventory_baseline(p.binding.actor.0, item.id.0)
                {
                    owned.insert(item.id.0);
                    metadata.insert(
                        item.id.0,
                        crate::game_inventory::FrozenInventoryItem {
                            corpse: None,
                            construction: saved.construction.clone(),
                            source_destination: self
                                .online_saves
                                .inventory_source_destination(p.binding.actor.0, item.id.0),
                            entity: saved.entity.clone(),
                            placement: Some(saved.placement.clone()),
                            persisted_version: 0,
                            enchantments: saved.enchantments.clone(),
                        },
                    );
                } else if let Some(source) = self
                    .world
                    .as_ref()
                    .expect("world retained")
                    .regions
                    .transient_source(item.id)
                {
                    metadata.insert(item.id.0, source.item.clone());
                }
            }
            let extra = evidence
                .rows
                .iter()
                .filter(|item| !owned.contains(&item.id.0))
                .count()
                + usize::from(matches!(
                    evidence.request,
                    InventoryRequest::SplitToContainer { .. }
                        | InventoryRequest::SplitToWorld { .. }
                        | InventoryRequest::SplitToWield { .. }
                ));
            if self
                .online_saves
                .inventory_count(p.binding.actor.0)
                .saturating_add(extra)
                > 1023
            {
                let key = p.key;
                let pending = lane.pending.as_mut().expect("inspected operation");
                pending.inspection = None;
                pending.rejection = Some(InventoryRejection::InvalidState);
                self.inventory
                    .failures
                    .insert(key, "inventory acquisition capacity".into());
                return self.project_inventory(lane);
            }
            let goto_draw = self.item_transition_draw(p.correlation, p.item, 32)?;
            let speech_draw = self.item_transition_draw(p.correlation, p.item, 0x100)?;
            let evidence = *lane
                .pending
                .as_mut()
                .expect("inspected operation")
                .inspection
                .take()
                .expect("inspected operation");
            lane.cold = Some(Box::pin(physical::prepare(
                self.bootstrap.store.clone(),
                self.bootstrap.pack.generation.clone(),
                self.bootstrap.assets.clone(),
                actor,
                physical::Inspection {
                    evidence,
                    goto_draw,
                    speech_draw,
                    spells: self.assets.spell_rows.clone(),
                },
                metadata,
                owned,
            )));
        }
        if lane
            .equipment
            .as_ref()
            .is_none_or(|gear| gear.revision_verified)
            && let Some(pending) = &mut lane.pending
            && let Some(command) = pending.request.take()
        {
            match self
                .simulation
                .input()
                .try_submit(Command::Inventory(command))
            {
                Ok(()) => {}
                Err(TrySendError::Full(Command::Inventory(command))) => {
                    pending.request = Some(command)
                }
                Err(TrySendError::Disconnected(Command::Inventory(command))) => {
                    pending.request = Some(command);
                    return Err("inventory owner ingress closed".into());
                }
                _ => unreachable!("typed inventory command"),
            }
        }
        let correlation = self.token()?;
        let durable = lane.service.poll(
            &self.simulation.input(),
            &mut self.online_saves,
            &self.saves.handle,
            correlation,
        );
        if let Some(completion) = lane.service.take_completion() {
            let Some(pending) = lane.pending.as_mut().filter(|p| {
                p.binding == completion.work.binding && p.saving && p.completion.is_none()
            }) else {
                lane.unexpected_completion = Some(completion);
                return Err(
                    "inventory completion ownership mismatch; exact result retained".into(),
                );
            };
            pending.completion = Some(completion);
        }
        if self.register_inventory_world_sources(lane)? {
            self.project_inventory(lane)?;
        }
        durable
    }
}

fn item_id(request: InventoryRequest) -> EntityId {
    match request {
        InventoryRequest::Move { item, .. }
        | InventoryRequest::Equip { item, .. }
        | InventoryRequest::Drop { item }
        | InventoryRequest::SplitToContainer { item, .. }
        | InventoryRequest::SplitToWorld { item, .. }
        | InventoryRequest::SplitToWield { item, .. } => item,
        InventoryRequest::Merge { source, .. } => source,
    }
}

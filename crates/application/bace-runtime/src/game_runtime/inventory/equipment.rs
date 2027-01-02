//! Equipment cold work is bounded to the one retained inventory request. All
//! effects and placement are revalidated by simulation before saving.
use super::*;
mod expiration;
#[cfg(test)]
mod expiry_tests;
mod preparation;
mod speech;
use bace_inventory::ItemPlace;
use bace_simulation::{
    PlayerReadSnapshot, PlayerSnapshotOutcome, PlayerSnapshotRequest, PreparedEquipmentPhysical,
};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV2};
pub(super) use speech::attach_speeches;
pub(super) struct EquipmentRuntime {
    expiry: Option<(u64, bace_inventory::lifespan::Lifespan, u64)>,
    approaching: bool,
    ground: Option<(
        Box<bace_simulation::InventoryInspection>,
        crate::game_inventory::FrozenInventoryItem,
    )>,
    pub(super) visibility: Option<crate::inventory_equipment_output::EquipmentVisibilityUpdate>,
    pub(super) visibility_accepted: bool,
    pub(super) fresh_registered: bool,
    pub(super) failure: Option<String>,
    context: ActionContext,
    request: InventoryRequest,
    capture: Option<u64>,
    snapshot: Option<(Arc<PlayerReadSnapshot>, u64)>,
    started: bool,
    physical: Option<Job<Result<PreparedEquipmentPhysical, String>>>,
    ready: Option<PreparedEquipmentPhysical>,
    stale_retries: u8,
    evidence: Option<Arc<preparation::Evidence>>,
    pub(super) revision_verified: bool,
}
impl EquipmentRuntime {
    pub(super) fn accept_pickup(
        &mut self,
        pending: &mut Pending,
        proof: Box<bace_simulation::InventoryInspection>,
    ) -> Result<(), String> {
        if !self.approaching
            || self.request != proof.request
            || self.context != proof.context
            || proof.target != Some(pending.item)
        {
            return Err("unexpected ground equipment proof".into());
        }
        let mut prepared = pending
            .prepared
            .take()
            .ok_or("ground preparation missing")?;
        if prepared.external.len() != 1 || proof.rows.len() != 1 {
            return Err("invalid ground equipment graph".into());
        }
        let mut source = prepared
            .external
            .pop()
            .ok_or("ground equipment source missing")?;
        let held = &proof.rows[0];
        if source.entity.object_id != held.id.0
            || held.id != pending.item
            || !matches!(source.placement, Some(ItemPlacementV2::World(_)))
            || source.entity.mutation_revision > held.revision
            || source.entity.state.weenie_id != held.template
        {
            return Err("ground equipment identity mismatch".into());
        }
        source.entity.mutation_revision = held.revision;
        self.ground = Some((proof, source));
        self.approaching = false;
        self.revision_verified = false;
        Ok(())
    }

    pub(super) fn acknowledge_visibility(&mut self, operation: u64) -> Result<(), String> {
        if self.visibility_accepted
            || self
                .visibility
                .as_ref()
                .is_none_or(|update| update.operation != operation)
        {
            return Err("equipment visibility correlation".into());
        }
        self.visibility_accepted = true;
        Ok(())
    }

    pub(super) fn avatar_key(&self) -> Option<&AvatarKey> {
        self.evidence.as_ref().map(|evidence| &evidence.avatar)
    }
    /// The owner rejected cold equipment inputs before reserving an operation.
    /// Re-capture the live player and gear graph rather than weakening the
    /// revision fence or asking the retail client to repeat its action.
    pub(super) fn restart_stale(&mut self, pending: &mut Pending, correlation: u64) -> Option<u8> {
        if self.stale_retries >= 2
            || pending.saving
            || pending.completion.is_some()
            || pending.sources_registered
        {
            return None;
        }
        self.stale_retries += 1;
        self.capture = None;
        self.snapshot = None;
        self.started = false;
        self.physical = None;
        self.ready = None;
        self.evidence = None;
        self.revision_verified = false;
        pending.correlation = correlation;
        pending.request = None;
        pending.prepared = None;
        pending.inspection = None;
        pending.motions.clear();
        Some(self.stale_retries)
    }
}
pub(super) fn new_lane(intent: EquipmentIntent, correlation: u64) -> InventoryLane {
    let EquipmentIntent {
        expiry,
        ground,
        key,
        binding,
        context,
        request,
    } = intent;
    let equipment = EquipmentRuntime {
        expiry,
        approaching: ground,
        ground: None,
        visibility: None,
        visibility_accepted: false,
        fresh_registered: false,
        failure: None,
        context,
        request,
        capture: None,
        snapshot: None,
        started: false,
        physical: None,
        ready: None,
        stale_retries: 0,
        evidence: None,
        revision_verified: ground,
    };
    let pending = Pending {
        key,
        item: item_id(request),
        action: request,
        sequence: context.sequence,
        rejection: None,
        binding,
        correlation,
        request: ground.then(|| {
            Box::new(InventoryCommand {
                correlation,
                kind: InventoryCommandKind::InspectLive { context, request },
            })
        }),
        prepared: None,
        saving: false,
        sources_registered: false,
        inspection: None,
        motions: VecDeque::new(),
        completion: None,
    };
    InventoryLane {
        equipment: Some(equipment),
        pending: Some(pending),
        ..Default::default()
    }
}

impl InventoryLane {
    fn owns_capture(&self, outcome: &PlayerSnapshotOutcome) -> bool {
        self.service.owns_capture(outcome)
            || self
                .equipment
                .as_ref()
                .is_some_and(|p| p.capture == Some(outcome.correlation))
    }
}

impl GameRuntime {
    pub(in crate::game_runtime) fn inventory_owns_capture(
        &self,
        outcome: &PlayerSnapshotOutcome,
    ) -> bool {
        self.inventory.exchange.owns_capture(outcome)
            || self.inventory.carried.owns_capture(outcome)
            || self
                .inventory
                .lanes()
                .any(|(_, lane)| lane.owns_capture(outcome))
    }
    pub(in crate::game_runtime) fn accept_inventory_capture(
        &mut self,
        outcome: PlayerSnapshotOutcome,
        unix: u64,
    ) -> Result<(), PlayerSnapshotOutcome> {
        if self.inventory.exchange.owns_capture(&outcome) {
            self.inventory.exchange.accept_capture(outcome, unix);
            return Ok(());
        }
        if self.inventory.carried.owns_capture(&outcome) {
            return self.inventory.carried.accept_capture(outcome, unix);
        }
        let owner = self
            .inventory
            .lanes()
            .find(|(_, lane)| lane.owns_capture(&outcome))
            .map(|(owner, _)| owner);
        let Some(owner) = owner else {
            return Err(outcome);
        };
        self.with_inventory_lane(owner, |runtime, lane| {
            runtime.accept_inventory_lane_capture(lane, outcome, unix)
        })
    }
    fn accept_inventory_lane_capture(
        &mut self,
        lane: &mut InventoryLane,
        outcome: PlayerSnapshotOutcome,
        unix: u64,
    ) -> Result<(), PlayerSnapshotOutcome> {
        if lane.service.owns_capture(&outcome) {
            let rejection = outcome
                .result
                .as_ref()
                .err()
                .map(|error| format!("inventory capture rejected: {error:?}"));
            let accepted = lane.service.accept_capture(outcome, unix);
            if accepted.is_ok()
                && let Some(reason) = rejection
                && let Some(owner) = lane.pending.as_ref()
            {
                self.inventory.failures.insert(owner.key, reason.clone());
                self.diagnostic(
                    "warn",
                    "game.inventory_capture_rejected",
                    &format!(
                        "session {} generation {} item {:#010x}: {reason}",
                        owner.key.id, owner.key.generation, owner.item.0
                    ),
                );
            }
            return accepted;
        }
        let Some(p) = lane
            .equipment
            .as_mut()
            .filter(|p| p.capture == Some(outcome.correlation))
        else {
            return Err(outcome);
        };
        p.capture = None;
        let owner = lane.pending.as_mut().expect("equipment request owner");
        match outcome.result {
            Ok(snapshot)
                if snapshot.binding() == owner.binding && snapshot.operation().is_none() =>
            {
                p.snapshot = Some((snapshot, unix))
            }
            result => {
                owner.rejection = Some(InventoryRejection::InvalidState);
                self.inventory
                    .failures
                    .insert(owner.key, format!("equipment capture rejected: {result:?}"));
            }
        }
        Ok(())
    }
    pub(super) fn poll_inventory_equipment(
        &mut self,
        lane: &mut InventoryLane,
    ) -> Result<(), String> {
        if lane.pending.is_none() {
            lane.equipment = None;
            return Ok(());
        }
        let Some(gear) = lane.equipment.as_ref() else {
            return Ok(());
        };
        if gear.approaching || lane.pending.as_ref().is_some_and(|p| p.rejection.is_some()) {
            return Ok(());
        }
        let awaiting_verification = gear.started
            && !gear.revision_verified
            && lane
                .pending
                .as_ref()
                .is_some_and(|pending| pending.request.is_some());
        if (!gear.started || awaiting_verification)
            && gear.capture.is_none()
            && gear.snapshot.is_none()
        {
            let correlation = self.token()?;
            let binding = lane.pending.as_ref().expect("equipment owner").binding;
            match self.simulation.input().try_submit(Command::PlayerSnapshot(
                PlayerSnapshotRequest {
                    correlation,
                    binding,
                    operation: None,
                },
            )) {
                Ok(()) => {
                    lane.equipment.as_mut().expect("equipment owner").capture = Some(correlation)
                }
                Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => {
                    return Err("equipment capture ingress closed".into());
                }
            }
        }
        self.verify_prepared_equipment_revision(lane)?;
        if lane
            .equipment
            .as_ref()
            .is_some_and(|p| !p.started && p.snapshot.is_some())
            && lane.cold.is_none()
        {
            let gear = lane.equipment.as_ref().expect("equipment owner");
            let (snapshot, unix) = gear.snapshot.as_ref().expect("equipment capture");
            let context = gear.context;
            let request = gear.request;
            let revision = snapshot.character().progression().revision();
            let (player, evidence) = self.equipment_preparation_sources(
                request,
                snapshot,
                *unix,
                gear.ground.as_ref().map(|(_, s)| s),
            )?;
            let speeches = self.equipment_speeches(&evidence.items)?;
            let ground = gear.ground.clone();
            let expiry = gear.expiry;
            let evidence = Arc::new(evidence);
            let manifest = self.bootstrap.assets.clone();
            let rows = self.assets.spell_rows.clone();
            let store = self.bootstrap.store.clone();
            let generation = self.bootstrap.pack.generation.clone();
            let cached_dat = self
                .inventory
                .avatar_dat
                .as_ref()
                .and_then(|(key, dat)| (key == &evidence.avatar).then(|| dat.clone()));
            let gear = lane.equipment.as_mut().expect("equipment owner");
            gear.evidence = Some(evidence.clone());
            gear.snapshot = None;
            lane.cold = Some(Box::pin(async move {
                let fresh_id = if matches!(request, InventoryRequest::SplitToWield { .. }) {
                    let source = evidence
                        .items
                        .iter()
                        .find(|i| i.entity.object_id == item_id(request).0)
                        .ok_or("split-to-wield source is not owned")?;
                    cold::check_split_source(request, &source.entity.state, None)?;
                    let ids = store
                        .allocate_dynamic_ids(1)
                        .await
                        .map_err(|e| e.to_string())?;
                    Some(EntityId(
                        *ids.first()
                            .filter(|_| ids.len() == 1)
                            .ok_or("split-to-wield identity count")?,
                    ))
                } else {
                    None
                };
                tokio::task::spawn_blocking(move || {
                    let mut assets =
                        crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                    let dat = match cached_dat {
                        Some(dat) => dat,
                        None => Arc::new(assets.prepare_avatar_dat(&player.player.entity.state)?),
                    };
                    let mut items = std::borrow::Cow::Borrowed(evidence.items.as_slice());
                    let stance = evidence
                        .stance
                        .map(|current| {
                            crate::world_admission::prepare_motion_chain(
                                &dat.motions,
                                &dat.animations,
                                crate::world_admission::MotionChainRequest {
                                    style: current.style,
                                    current_motion: current.substate,
                                    current_speed: current.speed,
                                    action: 0x8000_003c,
                                    action_speed: 1.,
                                    scale: f32::from_bits(evidence.avatar.scale_bits),
                                    modifiers: &[],
                                },
                            )
                        })
                        .transpose()?;
                    let mut authority = cold::authority(context.actor);
                    let mut split = None;
                    let mut fresh = None;
                    let target_id = if let Some(id) = fresh_id {
                        let source = items
                            .iter()
                            .find(|i| i.entity.object_id == item_id(request).0)
                            .ok_or("split-to-wield source is not owned")?;
                        let bace_storage_codec::PackLookup::Record(record) = generation
                            .lookup(bace_storage_codec::PackKey {
                                namespace: 1,
                                id: u64::from(source.entity.state.weenie_id),
                            })
                            .map_err(|e| e.to_string())?
                        else {
                            return Err("split-to-wield template missing".into());
                        };
                        let template = bace_content_tools::decode(record.bytes())
                            .map_err(|e| e.to_string())?;
                        authority.new_item = Some(id);
                        let (prepared, stack) = crate::inventory_service::prepare_split_request(
                            crate::inventory_service::SplitPreparationInput {
                                context,
                                request,
                                authority,
                                template: &template,
                                template_revision: generation.revision(),
                                fresh_id: id,
                                source: &source.entity.state,
                                source_vendor: false,
                                destination_corpse: false,
                                wield_requirements_met: true,
                                drop: None,
                            },
                        )?;
                        split = prepared.split;
                        let bace_inventory::ItemPlace::Contained {
                            container,
                            slot,
                            equipped,
                        } = stack.item.place
                        else {
                            return Err("split-to-wield final placement missing".into());
                        };
                        items.to_mut().push(bace_storage_codec::ItemSaveV4 {
                            previous: bace_storage_codec::ItemSaveV3 {
                                previous: ItemSaveV2 {
                                    entity: stack.frozen.entity.clone(),
                                    placement: ItemPlacementV2::Contained {
                                        container: container.0,
                                        slot,
                                        pack_slot: false,
                                        equipped,
                                    },
                                },
                                enchantments: vec![],
                            },
                            construction: None,
                        });
                        fresh = Some(stack);
                        id
                    } else {
                        item_id(request)
                    };
                    let target = items
                        .iter()
                        .find(|i| i.entity.object_id == target_id.0)
                        .ok_or("equipment target is not owned")?;
                    if let Some((revision, lifespan, _)) = expiry
                        && (revision != target.entity.mutation_revision
                            || bace_inventory::lifespan::Lifespan::from_item(&target.entity.state)
                                != Some(lifespan))
                    {
                        return Err("stale equipped item lifespan".into());
                    }
                    let wield = crate::player_assets::prepare_wield_policy(
                        context.actor,
                        &target.entity.state,
                        0,
                    );
                    let mut effects = crate::equipment_effects::prepare_equipment_effect_inputs(
                        context.actor,
                        revision,
                        &items,
                        &evidence.experience,
                        &dat.spells,
                        &rows,
                    )?;
                    attach_speeches(&mut effects, speeches, &items, &dat.spells, &rows)?;
                    let appearance = assets.prepare_entry_appearance(
                        &std::iter::once(&player.player.entity.state)
                            .chain(items.iter().map(|i| &i.entity.state))
                            .collect::<Vec<_>>(),
                    )?;
                    let equipment = Box::new(bace_simulation::PreparedEquipmentRequest {
                        request: InventoryPreparedRequest {
                            context,
                            request,
                            authority,
                            split,
                            drop: None,
                        },
                        wield,
                        effects,
                        stance,
                        slots: items
                            .iter()
                            .map(crate::player_assets::prepare_wield_slot)
                            .collect(),
                    });
                    let (command, external) = match ground {
                        Some((proof, source)) => (
                            InventoryCommandKind::ProposeGroundEquipment(equipment, proof),
                            vec![source],
                        ),
                        None => (
                            match expiry {
                                Some((revision, lifespan, unix_millis)) => {
                                    InventoryCommandKind::DequipExpired {
                                        request: equipment,
                                        revision,
                                        lifespan,
                                        unix_millis,
                                    }
                                }
                                None => InventoryCommandKind::ProposeEquipment(equipment),
                            },
                            vec![],
                        ),
                    };
                    Ok(cold::Prepared {
                        request: Some(command),
                        external,
                        fresh,
                        appearance: Some(appearance),
                        equipment_dat: Some(dat),
                    })
                })
                .await
                .map_err(|e| format!("equipment cold preparation: {e}"))?
            }));
            lane.equipment.as_mut().expect("equipment owner").started = true;
        }
        if let Some(done) = ready(&mut lane.equipment.as_mut().expect("equipment owner").physical) {
            match done {
                Ok(prepared) => {
                    lane.equipment.as_mut().expect("equipment owner").ready = Some(prepared)
                }
                Err(error) => {
                    let key = lane.pending.as_ref().expect("equipment owner").key;
                    self.diagnostic(
                        "error",
                        "game.equipment_preparation_failed",
                        &format!("session {} generation {}: {error}", key.id, key.generation),
                    );
                    self.inventory.failures.insert(key, error.clone());
                    lane.equipment.as_mut().expect("equipment owner").failure = Some(error);
                    return Ok(());
                }
            }
        }
        if lane.equipment.as_ref().is_some_and(|p| p.ready.is_some()) {
            let correlation = self.token()?;
            let prepared = lane
                .equipment
                .as_mut()
                .expect("equipment owner")
                .ready
                .take()
                .expect("ready equipment");
            if let Err(prepared) = lane
                .service
                .supply_equipment_physical(prepared, correlation)
            {
                lane.equipment.as_mut().expect("equipment owner").ready = Some(*prepared);
            }
        }
        self.start_captured_equipment_preparation(lane)?;
        Ok(())
    }
}
impl GameRuntime {
    /// Keep slow DAT and item preparation outside the exact actor revision
    /// window. All mutable dependencies must still match a fresh owner read.
    fn verify_prepared_equipment_revision(
        &mut self,
        lane: &mut InventoryLane,
    ) -> Result<(), String> {
        let gear = lane.equipment.as_mut().expect("equipment owner");
        let pending = lane.pending.as_mut().expect("equipment request owner");
        if !gear.started || gear.revision_verified || pending.request.is_none() {
            return Ok(());
        }
        let Some((snapshot, unix)) = gear.snapshot.as_ref() else {
            return Ok(());
        };
        let (_, current) = self.equipment_preparation_sources(
            gear.request,
            snapshot,
            *unix,
            gear.ground.as_ref().map(|(_, s)| s),
        )?;
        let revision = snapshot.character().progression().revision();
        let (InventoryCommandKind::DequipExpired { request, .. }
        | InventoryCommandKind::ProposeEquipment(request)
        | InventoryCommandKind::ProposeGroundEquipment(request, _)) = &mut pending
            .request
            .as_mut()
            .expect("equipment request retained")
            .kind
        else {
            return Err("unverified command is not an equipment proposal".into());
        };
        let evidence = gear
            .evidence
            .as_ref()
            .ok_or("equipment preparation evidence missing")?;
        if evidence.restamp(&current, revision, &mut request.effects) {
            gear.revision_verified = true;
            gear.snapshot = None;
        } else {
            let capture = gear.snapshot.take().expect("verified equipment capture");
            let correlation = self.token()?;
            if let Some(attempt) = gear.restart_stale(pending, correlation) {
                gear.snapshot = Some(capture);
                self.diagnostic(
                    "info",
                    "game.equipment_inputs_changed",
                    &format!(
                        "session {} generation {}: rebuilding gear (attempt {attempt}/2)",
                        pending.key.id, pending.key.generation
                    ),
                );
            } else {
                pending.rejection = Some(InventoryRejection::InvalidState);
                self.inventory
                    .failures
                    .insert(pending.key, "equipment inputs changed".into());
            }
        }
        Ok(())
    }

    fn start_captured_equipment_preparation(
        &mut self,
        lane: &mut InventoryLane,
    ) -> Result<(), String> {
        let gear = lane.equipment.as_ref().expect("equipment owner");
        if gear.physical.is_some() || gear.ready.is_some() || gear.failure.is_some() {
            return Ok(());
        }
        let Some((work, snapshot, unix)) = lane.service.equipment_capture() else {
            return Ok(());
        };
        let dat = lane
            .pending
            .as_ref()
            .and_then(|p| p.prepared.as_ref())
            .and_then(|p| p.equipment_dat.clone())
            .ok_or("equipment DAT closure missing")?;
        let job = self.equipment_physical_job(work, snapshot, unix, dat)?;
        lane.equipment.as_mut().expect("equipment owner").physical = Some(job);
        Ok(())
    }

    pub(in crate::game_runtime) fn equipment_physical_job(
        &self,
        work: &crate::inventory_service::InventoryWork,
        snapshot: &Arc<PlayerReadSnapshot>,
        unix: u64,
        dat: Arc<crate::player_assets::PreparedAvatarDat>,
    ) -> Result<Job<Result<PreparedEquipmentPhysical, String>>, String> {
        let baseline = self
            .online_saves
            .baseline(work.binding.actor.0)
            .ok_or("equipment baseline missing")?
            .0;
        let player = crate::player_saves::freeze_player_operation_baseline(
            baseline,
            snapshot,
            crate::inventory_service::wearer_snapshot_operation(
                snapshot,
                work.operation.ticket.operation,
            )?,
            work.operation.actor_revision,
            unix,
        )
        .map_err(|e| e.to_string())?;
        let mut items = self.online_saves.operation_inventory_baselines(snapshot)?;
        // The pre-commit character snapshot deliberately excludes the
        // unowned world source. Use its exact held registry, including any
        // enchantments that advanced during approach.
        let mut ground_registry = None;
        for source in &work.external {
            let mut source = source.clone();
            let id = EntityId(source.entity.object_id);
            let entries = work
                .operation
                .enchantments
                .get(&id)
                .cloned()
                .unwrap_or_default();
            if entries.is_empty()
                && !source.enchantments.is_empty()
                && !work.operation.enchantments.contains_key(&id)
            {
                return Err("ground equipment registry missing".into());
            }
            source.enchantments = entries
                .iter()
                .map(crate::enchantment_saves::freeze_enchantment)
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?;
            if ground_registry.replace((id, entries)).is_some() {
                return Err("multiple ground equipment sources".into());
            }
            items.push(source);
        }
        if let Some(fresh) = work.fresh.as_ref() {
            if items
                .iter()
                .any(|item| item.entity.object_id == fresh.item.id.0)
            {
                return Err("fresh equipment split already has a baseline".into());
            }
            items.push(fresh.frozen.clone());
        }
        let patch = work
            .operation
            .equipment
            .clone()
            .ok_or("equipment effect companion missing")?;
        crate::equipment_effects::overlay_equipment_item_sources(&mut items, &patch)
            .map_err(|e| e.to_string())?;
        for change in &work.operation.ticket.proposal.changes {
            let source = items
                .iter_mut()
                .find(|i| i.entity.object_id == change.after.id.0)
                .ok_or("equipment proposal item missing")?;
            if change.after.place == ItemPlace::Removed
                && (expiration::retirement(&work.operation).is_some()
                    || matches!(
                        snapshot.operation(),
                        Some((
                            bace_simulation::PlayerSnapshotOperation::NpcHandIn { .. },
                            _
                        ))
                    ))
            {
                // Keep the immutable source available to Unwield scripts below.
                // Exclude it from the resulting physical equipment profile.
                source.placement = None;
                continue;
            }
            let ItemPlace::Contained {
                container,
                slot,
                equipped,
            } = change.after.place
            else {
                return Err("equipment candidate leaves carried graph".into());
            };
            source.entity.mutation_revision = change.after.revision;
            source.placement = Some(ItemPlacementV2::Contained {
                container: container.0,
                slot,
                pack_slot: change.after.pack_slot,
                equipped,
            });
            if change.after.maximum_stack > 1
                || source
                    .entity
                    .state
                    .properties
                    .ints
                    .iter()
                    .any(|p| p.id == 12)
            {
                crate::game_inventory::set(
                    &mut source.entity.state.properties.ints,
                    12,
                    i32::try_from(change.after.stack)
                        .map_err(|_| "equipment candidate stack overflow")?,
                );
            }
            if change
                .before
                .as_ref()
                .is_none_or(|before| before.stack != change.after.stack)
                && !change.after.is_container
            {
                crate::game_inventory::set(
                    &mut source.entity.state.properties.ints,
                    5,
                    i32::try_from(
                        u64::from(change.after.stack) * u64::from(change.after.unit_burden),
                    )
                    .map_err(|_| "equipment candidate burden overflow")?,
                );
                crate::game_inventory::set(
                    &mut source.entity.state.properties.ints,
                    19,
                    i32::try_from(
                        u64::from(change.after.stack) * u64::from(change.after.unit_value),
                    )
                    .map_err(|_| "equipment candidate value overflow")?,
                );
            }
        }
        let mut item_motion = None;
        let mut item_scripts = Vec::new();
        for (id, _, trigger) in work.operation.equipment_triggers() {
            let Some(item) = items.iter().find(|i| i.entity.object_id == id.0) else {
                return Err("equipment trigger source missing".into());
            };
            // Transitions arrive in Unwield then Wield order. The final
            // stationary command determines the resulting forward state.
            if let Some(command) =
                bace_emotes::NativeProgram::equipment_motion(&item.entity.state, trigger)
            {
                item_motion = Some((id, item.entity.state.weenie_id, trigger, command));
            }
            if let Some(program) =
                bace_emotes::ItemQuestProgram::prepare(&item.entity.state, trigger)
                && program.selected(self.item_transition_draw(
                    work.operation.ticket.operation,
                    id,
                    trigger as u32,
                )?)
            {
                item_scripts.push((id, program));
            }
        }
        let items = items
            .into_iter()
            .filter(|i| {
                !work.operation.ticket.proposal.changes.iter().any(|c| {
                    c.after.id.0 == i.entity.object_id && c.after.place == ItemPlace::Removed
                })
            })
            .map(|i| {
                Ok(bace_storage_codec::ItemSaveV4 {
                    previous: bace_storage_codec::ItemSaveV3 {
                        previous: ItemSaveV2 {
                            entity: i.entity,
                            placement: i
                                .placement
                                .ok_or("equipment candidate placement missing")?,
                        },
                        enchantments: i.enchantments,
                    },
                    construction: i.construction.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let actor = work.binding.actor;
        let revision = work.operation.actor_revision;
        let fresh_item = work.fresh.as_ref().map(|stack| stack.item.id);
        let snapshot = snapshot.clone();
        let shapes = self.assets.projectile_shapes.clone();
        let manifest = self.bootstrap.assets.clone();
        let generation = self.bootstrap.pack.generation.clone();
        Ok(Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let registry = patch
                    .registry(actor)
                    .map_err(|_| "equipment candidate registry")?;
                let registry = registry
                    .as_ref()
                    .or_else(|| snapshot.enchantments())
                    .ok_or("equipment wearer registry missing")?;
                let mut item_registries = snapshot
                    .item_enchantments()
                    .iter()
                    .map(|(id, r)| {
                        bace_magic::EnchantmentRegistry::restore(
                            r.capacity(),
                            r.revision(),
                            r.entries().to_vec(),
                        )
                        .map(|r| (*id, r))
                        .map_err(|_| "equipment registry snapshot")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let ground_item = ground_registry.as_ref().map(|(id, _)| *id);
                if let Some((id, entries)) = ground_registry {
                    if item_registries.iter().any(|(item, _)| *item == id) {
                        return Err("ground equipment registry already owned".into());
                    }
                    item_registries.push((
                        id,
                        bace_magic::EnchantmentRegistry::restore(4096, 0, entries)
                            .map_err(|_| "invalid held equipment registry")?,
                    ));
                }
                if let Some(id) = fresh_item {
                    if item_registries.iter().any(|(item, _)| *item == id) {
                        return Err("fresh equipment registry already exists".into());
                    }
                    item_registries.push((
                        id,
                        bace_magic::EnchantmentRegistry::new(4096)
                            .map_err(|_| "fresh equipment registry capacity")?,
                    ));
                }
                for change in patch.registries.iter().filter(|r| r.actor != actor) {
                    let current = item_registries
                        .iter_mut()
                        .find(|(id, _)| *id == change.actor)
                        .ok_or("equipment registry owner missing")?;
                    if current.1.entries() != change.before {
                        return Err("equipment registry before-image mismatch".into());
                    }
                    current.1 = patch
                        .registry(change.actor)
                        .map_err(|_| "equipment candidate item registry")?
                        .ok_or("equipment candidate item registry missing")?;
                }
                let mut experience = snapshot.item_experience().to_vec();
                for change in &patch.item_experience {
                    let current = experience.iter().position(|p| p.item == change.item);
                    // A previously dropped item's old owner is fenced by the
                    // simulation patch and cannot be in this carried snapshot.
                    let expected = if Some(change.item) == ground_item {
                        None
                    } else {
                        change.before.as_ref()
                    };
                    if current.map(|i| &experience[i]) != expected {
                        return Err("equipment experience before-image mismatch".into());
                    }
                    if let Some(index) = current {
                        experience.remove(index);
                    }
                    if let Some(next) = &change.after {
                        experience.push(next.clone());
                    }
                }
                let mut shapes = (*shapes).clone();
                for item in &items {
                    if matches!(
                        item.placement,
                        ItemPlacementV2::Contained {
                            equipped: 0x800000 | 0x400000,
                            ..
                        }
                    ) && !shapes.contains_key(&item.entity.state.weenie_id)
                    {
                        let mut assets =
                            crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                        shapes.insert(
                            item.entity.state.weenie_id,
                            assets.prepare_world_item_shape(&item.entity.state)?,
                        );
                    }
                }
                let mut prepared = crate::player_assets::prepare_equipment_physical_view(
                    crate::player_assets::EquipmentPhysicalViewInput {
                        previous_style: snapshot.entry_motion().map(|m| m.style),
                        actor,
                        before_revision: revision,
                        source: &player.player.entity.state,
                        character: snapshot.character().progression(),
                        registry,
                        item_registries: item_registries.iter().map(|(id, r)| (*id, r)).collect(),
                        item_experience: &experience,
                        items: &items,
                        dat: &dat,
                        projectile_shapes: &shapes,
                    },
                )?;
                let mut assets = crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                prepared.item_scripts = item_scripts;
                prepared.item_motion = item_motion;
                prepared.server_magic = assets
                    .prepare_proc_magic(
                        &generation,
                        &dat.spells,
                        &prepared.magic_damage,
                        &prepared.source.profile,
                    )?
                    .batch;
                Ok(prepared)
            })
            .await
            .map_err(|e| format!("equipment physical cold preparation: {e}"))?
        }))
    }
}

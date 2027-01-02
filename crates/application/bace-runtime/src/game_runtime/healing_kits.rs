//! ACE Healer UseWithTarget route. One retained action survives cold content,
//! simulation output, exact durable receipt and canonical client publication.
mod contracts;
mod feed_pet;
pub(super) mod food_magic;
mod keys;
mod output;
pub(in crate::game_runtime) mod preparation;
mod redeem;
mod scroll;
mod signal_gem;
use super::*;
use crate::healing_kit_service::{HealingKitCompletion, HealingKitService};
use bace_gameplay_api::{ActionContext, CharacterBinding};
use bace_simulation::{
    Command, HealingKitCommand, HealingKitDecision, HealingKitOutcome, HealingKitTicket,
};
use bace_transport::ReceivedMessage;
use bace_types::EntityId;
use rand_core::{OsRng, RngCore};
use std::sync::mpsc::TrySendError;

type PreparedHealingResult = Result<
    (
        bace_simulation::PreparedHealingKit,
        Arc<bace_motion::PreparedMotionChain>,
    ),
    String,
>;

// These immediate gem paths have no skill or level predicates. Recheck
// AllowedActivator against the authenticated actor on the frozen instance.
fn direct_gem_activation(
    w: &bace_content::WeenieV1,
    actor: EntityId,
    cooldown: Option<i32>,
) -> bool {
    let Ok(mut activation) = crate::player_assets::prepare_item_activation_requirements(w) else {
        return false;
    };
    activation
        .allowed_activator
        .take()
        .is_none_or(|id| id == actor.0)
        && activation
            == bace_inventory::ActivationRequirements {
                object: bace_inventory::ActivationObject::RestrictedOlthoi,
                cooldown,
                ..Default::default()
            }
}

enum PreparedUse {
    Redemption(Box<redeem::Reward>),
    Animated(
        Box<bace_simulation::PreparedHealingKit>,
        Arc<bace_motion::PreparedMotionChain>,
    ),
    Key(Box<bace_simulation::PreparedKey>),
}

enum Phase {
    Capture,
    Capturing(u64),
    Captured(Arc<bace_simulation::PlayerReadSnapshot>, u64),
    Preparing,
    Ready(Box<Option<HealingKitCommand>>),
    Submitted,
    Animating,
    Saving,
    Finished,
    Signaled(Option<String>),
    CraftToolSound(u32),
    Rejected(bace_simulation::HealingKitError),
}
struct Pending {
    key: SessionKey,
    context: ActionContext,
    item: EntityId,
    name: String,
    target_name: String,
    healer_name: String,
    patient: Option<(SessionKey, CharacterBinding)>,
    patient_delivered: bool,
    lock_incarnation: Option<u64>,
    weenie_type: u32,
    vital: Option<bace_entity::EntityVital>,
    pet_give: Option<Arc<str>>,
    reward: Option<Box<redeem::Reward>>,
    food: Option<(u32, i32)>,
    scroll: Option<Arc<bace_simulation::PreparedScroll>>,
    revision: u64,
    target: EntityId,
    correlation: u64,
    motion: Option<(u32, u32)>,
    return_style: Option<u32>,
    phase: Phase,
    ticket: Option<HealingKitTicket>,
    completion: Option<HealingKitCompletion>,
}
impl Pending {
    fn delays_combat_mode(&self) -> bool {
        // Healer or scroll, including while cold preparation is still in flight.
        self.pet_give.is_none() && matches!(self.weenie_type, 28 | 34)
    }
}
pub(super) struct HealingKitRuntime {
    service: HealingKitService,
    pending: Option<Pending>,
    cold: Option<Job<Result<PreparedUse, String>>>,
    unexpected: Option<Box<HealingKitOutcome>>,
    failures: BTreeMap<SessionKey, String>,
    mode_delay: BTreeMap<SessionKey, std::time::Instant>,
}
impl HealingKitRuntime {
    pub(super) fn new() -> Self {
        Self {
            service: HealingKitService::new(),
            pending: None,
            cold: None,
            unexpected: None,
            failures: BTreeMap::new(),
            mode_delay: BTreeMap::new(),
        }
    }
    pub(super) fn has_pending(&self) -> bool {
        self.pending.is_some()
            || self.cold.is_some()
            || self.service.has_pending()
            || self.unexpected.is_some()
    }
    pub(super) fn owns_capture(&self, outcome: &bace_simulation::PlayerSnapshotOutcome) -> bool {
        self.service.owns_capture(outcome)
            || self
                .pending
                .as_ref()
                .is_some_and(|p| matches!(p.phase, Phase::Capturing(c) if c == outcome.correlation))
    }
    pub(super) fn accept_capture(
        &mut self,
        outcome: bace_simulation::PlayerSnapshotOutcome,
        unix: u64,
    ) -> Result<(), bace_simulation::PlayerSnapshotOutcome> {
        if self.service.owns_capture(&outcome) {
            return self.service.accept_capture(outcome, unix);
        }
        let Some(p) = self
            .pending
            .as_mut()
            .filter(|p| matches!(p.phase, Phase::Capturing(c) if c == outcome.correlation))
        else {
            return Err(outcome);
        };
        match outcome.result {
            Ok(snapshot) if snapshot.binding().actor == p.context.actor => {
                p.phase = Phase::Captured(snapshot, unix)
            }
            Err(error) => {
                p.phase = Phase::Capture;
                self.failures
                    .insert(p.key, format!("healing preparation capture: {error:?}"));
            }
            other => {
                return Err(bace_simulation::PlayerSnapshotOutcome {
                    correlation: outcome.correlation,
                    result: other,
                });
            }
        }
        Ok(())
    }
}
impl GameRuntime {
    pub fn healing_kit_failure(&self, key: SessionKey) -> Option<&str> {
        self.healing_kits
            .failures
            .get(&key)
            .map(String::as_str)
            .or_else(|| {
                self.healing_kit_ingress_blocked(key)
                    .then(|| self.healing_kits.service.blocked())
                    .flatten()
            })
    }
    // ACE Player_Combat.HandleActionChangeCombatMode waits for NextUseTime
    // plus UseTimeEpsilon (50 ms). Leave the reliable message in ingress.
    pub(super) fn healing_delays_combat_mode(&self, key: SessionKey) -> bool {
        self.healing_kits
            .mode_delay
            .get(&key)
            .is_some_and(|until| std::time::Instant::now() < *until)
            // Keep the owner's completion and return-to-ready messages ahead
            // of a mode change even under reliable output backpressure.
            || self.healing_kits.pending.as_ref().is_some_and(|p| p.delays_combat_mode() && p.key == key)
    }
    pub(super) fn healing_kit_ingress_blocked(&self, key: SessionKey) -> bool {
        self.healing_kits
            .pending
            .as_ref()
            .is_some_and(|p| p.key == key || p.patient.is_some_and(|(k, _)| k == key))
    }
    pub(super) fn retry_healing_kit(&mut self, key: SessionKey) -> bool {
        if self.healing_kit_ingress_blocked(key) && self.healing_kits.service.blocked().is_some() {
            self.healing_kits.service.retry();
            self.healing_kits.failures.remove(&key);
            true
        } else {
            false
        }
    }
    pub(super) fn forget_healing_kit_session(&mut self, key: SessionKey) -> Result<(), String> {
        if self.healing_kit_ingress_blocked(key) {
            return Err("healing kit durable work remains pending".into());
        }
        self.healing_kits.failures.remove(&key);
        self.healing_kits.mode_delay.remove(&key);
        Ok(())
    }
    pub(super) fn handle_healing_kit_message(
        &mut self,
        key: SessionKey,
        message: &ReceivedMessage,
    ) -> Result<inventory::InventoryIngress, String> {
        use bace_wire::opcode::GameActionType as Action;
        use inventory::InventoryIngress as I;
        // Only the crafting owner decodes salvage lists and rejects bad counts.
        if !bace_wire::GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
            .is_ok_and(|a| matches!(a.action, Action::Use | Action::UseWithTarget))
        {
            return Ok(I::Unsupported);
        }
        let Some(session) = self.sessions.get(&key) else {
            return Ok(I::Blocked);
        };
        let Some(loading) = &session.loading else {
            return Ok(I::Unsupported);
        };
        let binding = loading.loaded.binding;
        let context = ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence: message.sequence,
        };
        let (source_id, target_id, kind) = match bace_session::decode_crafting(
            bace_session::SessionState::WorldConnected,
            context,
            &message.bytes,
            self.limits.message_bytes,
        ) {
            Ok(value) => match value.request {
                bace_wire::CraftingAction::UseWithTarget {
                    source_id,
                    target_id,
                } => (source_id, target_id, 28),
                _ => return Ok(I::Unsupported),
            },
            Err(bace_session::DispatchError::UnsupportedAction(_)) => {
                match bace_session::decode_skill_device(
                    bace_session::SessionState::WorldConnected,
                    context,
                    &message.bytes,
                    self.limits.message_bytes,
                ) {
                    Ok(value) => match value.request {
                        bace_session::SkillDeviceAction::Use { item } => {
                            (item, binding.actor.0, 18)
                        }
                        _ => return Ok(I::Unsupported),
                    },
                    Err(
                        bace_session::DispatchError::UnsupportedAction(_)
                        | bace_session::DispatchError::InvalidTarget(_),
                    ) => return Ok(I::Unsupported),
                    Err(error) => return Err(format!("consumable input: {error:?}")),
                }
            }
            Err(error) => return Err(format!("healing-kit input: {error:?}")),
        };
        let item = EntityId(source_id);
        let Some(saved) = self
            .online_saves
            .inventory_baseline(binding.actor.0, source_id)
        else {
            return Ok(I::Unsupported);
        };
        let signal = kind == 18 && signal_gem::is_signal_gem(&saved.entity.state);
        let tool_sound = (kind == 18)
            .then(|| signal_gem::tool_sound(&saved.entity.state))
            .flatten();
        let redemption = kind == 18 && redeem::candidate(&saved.entity.state);
        let contract = (kind == 18)
            .then(|| contracts::prepare(&saved.entity.state, binding.actor))
            .flatten();
        if contract.is_none()
            && !redemption
            && tool_sound.is_none()
            && !signal
            && !matches!(
                (kind, saved.entity.state.weenie_type),
                (18, 18 | 34) | (28, 28 | 22 | 23)
            )
        {
            return Ok(I::Unsupported);
        }
        if self.healing_kits.has_pending()
            || self.inventory.has_pending()
            || self.crafting.has_pending()
        {
            return Ok(I::Blocked);
        }
        if !self.players.entered(binding.actor) || session.terminated || session.disconnected {
            return Ok(I::Blocked);
        }
        if binding.account != session.account.id || binding.session.0 != key.generation {
            return Err("healing-kit authenticated binding mismatch".into());
        }
        let name = saved
            .entity
            .state
            .properties
            .strings
            .iter()
            .find(|p| p.id == 1)
            .map_or("Healing Kit".to_owned(), |p| p.value.clone());
        let healer_name = loading.loaded.player.player.name.clone();
        let other = target_id != binding.actor.0;
        let is_key = matches!(saved.entity.state.weenie_type, 22 | 23);
        let lock_incarnation =
            if is_key && other && self.visibility.service.knows(key, EntityId(target_id)) {
                self.visibility
                    .service
                    .lock_incarnation(EntityId(target_id))
            } else {
                None
            };
        let patient = if other
            && !is_key
            && kind == 28
            && self.visibility.service.knows(key, EntityId(target_id))
            && self.players.entered(EntityId(target_id))
        {
            self.players
                .replication(EntityId(target_id))
                .and_then(|replica| {
                    let session = self.sessions.get(&replica.key)?;
                    if session.disconnected
                        || session.terminated
                        || session.loading.as_ref()?.loaded.binding != replica.binding
                    {
                        return None;
                    }
                    Some((replica.key, replica.binding))
                })
        } else {
            None
        };
        let target_name = if is_key {
            self.visibility
                .service
                .registered_object_name(EntityId(target_id))
                .unwrap_or("lock")
                .to_owned()
        } else {
            patient
                .and_then(|(key, _)| self.sessions.get(&key)?.loading.as_ref())
                .map_or_else(
                    || healer_name.clone(),
                    |loading| loading.loaded.player.player.name.clone(),
                )
        };
        let revision = saved.entity.mutation_revision;
        let weenie_type = saved.entity.state.weenie_type;
        let signal_profile = signal.then(|| signal_gem::prepare(&saved.entity.state));
        let correlation = self.token()?;
        self.healing_kits.failures.remove(&key);
        self.healing_kits.pending = Some(Pending {
            key,
            context,
            item,
            name,
            target_name,
            healer_name,
            patient,
            patient_delivered: false,
            lock_incarnation,
            weenie_type,
            vital: None,
            pet_give: None,
            reward: None,
            food: None,
            scroll: None,
            revision,
            target: EntityId(target_id),
            correlation,
            motion: None,
            return_style: None,
            phase: if let Some(profile) = contract {
                Phase::Ready(Box::new(Some(HealingKitCommand::ActivateContract {
                    correlation,
                    context,
                    item,
                    item_revision: revision,
                    profile: Box::new(profile),
                })))
            } else if let Some((template, sound)) = tool_sound {
                Phase::Ready(Box::new(Some(HealingKitCommand::CraftToolSound {
                    correlation,
                    context,
                    item,
                    item_revision: revision,
                    template,
                    sound,
                })))
            } else if let Some(profile) = signal_profile {
                match profile {
                    Ok(profile) => {
                        let mut event = [0; 16];
                        OsRng
                            .try_fill_bytes(&mut event)
                            .map_err(|e| e.to_string())?;
                        Phase::Ready(Box::new(Some(HealingKitCommand::SignalGem {
                            correlation,
                            context,
                            item,
                            item_revision: revision,
                            event,
                            profile: Box::new(profile),
                        })))
                    }
                    Err(error) => {
                        self.healing_kits.failures.insert(key, error);
                        Phase::Rejected(bace_simulation::HealingKitError::Content)
                    }
                }
            } else if is_key && lock_incarnation.is_none() {
                Phase::Rejected(bace_simulation::HealingKitError::Key(
                    bace_interactions::KeyUseError::CannotLockOrUnlock,
                ))
            } else if !is_key && other && patient.is_none() {
                Phase::Rejected(bace_simulation::HealingKitError::UnsupportedTarget)
            } else {
                Phase::Capture
            },
            ticket: None,
            completion: None,
        });
        self.diagnostic(
            "info",
            "game.healing_kit_use",
            &format!(
                "session {} generation {} item {source_id:#010x} target {target_id:#010x}",
                key.id, key.generation
            ),
        );
        Ok(I::Accepted)
    }
    pub(super) fn poll_healing_kits(&mut self) -> Result<(), String> {
        if self.healing_kits.unexpected.is_some() {
            return Err("uncorrelated healing owner output retained".into());
        }
        for _ in 0..self.limits.work_per_poll {
            let Ok(outcome) = self.simulation.healing_kit_outcomes().try_recv() else {
                break;
            };
            let Some(pending) = self.healing_kits.pending.as_mut() else {
                self.healing_kits.unexpected = Some(Box::new(outcome));
                return Err("healing-kit outcome without request".into());
            };
            if matches!(pending.phase, Phase::Saving) {
                self.healing_kits
                    .service
                    .accept_owner(outcome)
                    .map_err(|outcome| {
                        let error = format!(
                            "healing-kit durable resolution mismatch: {:?}",
                            outcome.result.as_ref().err()
                        );
                        self.healing_kits
                            .failures
                            .insert(pending.key, error.clone());
                        self.healing_kits.unexpected = Some(outcome);
                        error
                    })?;
                continue;
            }
            if !matches!(pending.phase, Phase::Submitted | Phase::Animating)
                || outcome.correlation != pending.correlation
                || outcome.context != Some(pending.context)
            {
                self.healing_kits.unexpected = Some(Box::new(outcome));
                return Err("healing-kit proposal correlation mismatch".into());
            }
            if matches!(pending.phase, Phase::Animating) && pending.delays_combat_mode() {
                self.healing_kits.mode_delay.insert(
                    pending.key,
                    std::time::Instant::now() + std::time::Duration::from_millis(50),
                );
            }
            match outcome.result {
                Ok(HealingKitDecision::CraftToolSound { item, sound })
                    if pending.weenie_type == 44 && pending.item == item =>
                {
                    pending.phase = Phase::CraftToolSound(sound);
                }
                Ok(HealingKitDecision::Signaled { announcement, .. })
                    if pending.weenie_type == 38 =>
                {
                    pending.phase = Phase::Signaled(announcement);
                }
                Ok(HealingKitDecision::Approaching) if pending.patient.is_some() => {}
                Ok(HealingKitDecision::Approaching) if pending.pet_give.is_some() => {
                    pending.phase = Phase::Ready(Box::new(Some(HealingKitCommand::PollPetGive {
                        context: pending.context,
                        correlation: pending.correlation,
                        pet: pending.target,
                        cancel: false,
                    })));
                }
                Ok(HealingKitDecision::MotionStarted {
                    actor,
                    style,
                    command,
                }) if actor == pending.context.actor && pending.motion.is_none() => {
                    pending.motion = Some((style, command));
                    pending.phase = Phase::Animating;
                }
                Ok(HealingKitDecision::Proposed(ticket))
                    if ticket.context == pending.context
                        && ticket.unlock == pending.lock_incarnation.map(|_| pending.target)
                        && ticket.patient.map(|(b, _)| b) == pending.patient.map(|(_, b)| b) =>
                {
                    let mut identity = [0; 16];
                    OsRng
                        .try_fill_bytes(&mut identity)
                        .map_err(|error| error.to_string())?;
                    let binding = CharacterBinding {
                        actor: pending.context.actor,
                        account: pending.context.account,
                        session: pending.context.session,
                    };
                    self.healing_kits
                        .service
                        .stage(
                            identity,
                            binding,
                            ticket.clone(),
                            pending.reward.as_ref().map(|reward| reward.frozen.clone()),
                        )
                        .map_err(|_| "healing-kit service busy".to_owned())?;
                    pending.ticket = Some(ticket);
                    pending.phase = Phase::Saving;
                }
                Err(error) => {
                    self.healing_kits
                        .failures
                        .insert(pending.key, format!("healing-kit: {error:?}"));
                    pending.phase = Phase::Rejected(error);
                }
                _ => {
                    self.healing_kits.unexpected = Some(Box::new(outcome));
                    return Err("healing-kit unexpected owner decision".into());
                }
            }
        }
        if self
            .healing_kits
            .pending
            .as_ref()
            .is_some_and(|p| matches!(p.phase, Phase::Capture))
        {
            let correlation = self.token()?;
            let p = self
                .healing_kits
                .pending
                .as_mut()
                .expect("healing capture owner");
            let binding = CharacterBinding {
                actor: p.context.actor,
                account: p.context.account,
                session: p.context.session,
            };
            match self.simulation.input().try_submit(Command::PlayerSnapshot(
                bace_simulation::PlayerSnapshotRequest {
                    correlation,
                    binding,
                    operation: None,
                },
            )) {
                Ok(()) => p.phase = Phase::Capturing(correlation),
                Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => {
                    return Err("healing preparation snapshot input closed".into());
                }
            }
        }
        if self.healing_kits.cold.is_none() {
            let captured = self
                .healing_kits
                .pending
                .as_ref()
                .and_then(|p| match &p.phase {
                    Phase::Captured(snapshot, unix) => Some((
                        p.key,
                        p.context.actor,
                        p.item,
                        p.target,
                        p.patient.is_some(),
                        snapshot.clone(),
                        *unix,
                    )),
                    _ => None,
                });
            if let Some((key, actor, item, target, other, snapshot, unix)) = captured {
                let table = self
                    .sessions
                    .get(&key)
                    .and_then(|s| s.loading.as_ref())
                    .and_then(|l| l.spell_table.clone());
                let baseline = self
                    .online_saves
                    .baseline(actor.0)
                    .ok_or("healing player baseline missing")?
                    .0;
                let player = crate::player_saves::freeze_player_snapshot(baseline, &snapshot, unix)
                    .map_err(|error| error.to_string())?;
                let source = self
                    .online_saves
                    .inventory_baseline(actor.0, item.0)
                    .ok_or("healing item baseline missing")?
                    .entity
                    .state
                    .clone();
                let resistance = if source.weenie_type == 23 {
                    self.world
                        .as_ref()
                        .and_then(|w| w.regions.appraisal_source(target))
                        .and_then(|w| w.properties.ints.iter().find(|p| p.id == 38))
                        .map(|p| p.value)
                } else {
                    None
                };
                let current = snapshot
                    .entry_motion()
                    .ok_or("healing accepted motion state missing")?;
                let generation = self.bootstrap.pack.generation.clone();
                let manifest = self.bootstrap.assets.clone();
                let store = self.bootstrap.store.clone();
                self.healing_kits.cold = Some(Box::pin(async move {
                    if matches!(source.weenie_type, 38 | 44) {
                        return redeem::prepare(store, generation, manifest, actor, source, unix)
                            .await
                            .map(PreparedUse::Redemption);
                    }
                    tokio::task::spawn_blocking(move || {
                        if source.weenie_type == 34 {
                            let mut assets =
                                crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                            return scroll::prepare(
                                &mut assets,
                                &player.player.entity.state,
                                current,
                                &source,
                                table.as_deref().ok_or("scroll table missing")?,
                            )
                            .map(|(profile, motion)| {
                                PreparedUse::Animated(Box::new(profile), motion)
                            });
                        }
                        let bace_storage_codec::PackLookup::Record(record) = generation
                            .lookup(bace_storage_codec::PackKey {
                                namespace: 1,
                                id: u64::from(source.weenie_id),
                            })
                            .map_err(|error| error.to_string())?
                        else {
                            return Err("healing-kit template missing".into());
                        };
                        let template = bace_content_tools::decode(record.bytes())
                            .map_err(|error| error.to_string())?;
                        if matches!(source.weenie_type, 22 | 23) {
                            return keys::prepare(&source, &template, resistance)
                                .map(|key| PreparedUse::Key(Box::new(key)));
                        }
                        let mut profile = preparation::profile(&source, &template)?;
                        if let Some(food) = &mut profile.consumable {
                            food.spell =
                                food_magic::prepare(&manifest, &generation, &source, actor)?;
                        }
                        let mut assets =
                            crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                        let motion = if profile.consumable.is_some() {
                            assets.prepare_consumable_motion(
                                &player.player.entity.state,
                                current,
                                profile.motion(),
                            )?
                        } else if other {
                            assets
                                .prepare_heal_other_motion(&player.player.entity.state, current)?
                        } else {
                            assets.prepare_healing_motion(&player.player.entity.state, current)?
                        };
                        Ok(PreparedUse::Animated(Box::new(profile), motion))
                    })
                    .await
                    .map_err(|error| error.to_string())?
                }));
                self.healing_kits
                    .pending
                    .as_mut()
                    .expect("healing cold owner")
                    .phase = Phase::Preparing;
            }
        }
        if let Some(result) = ready(&mut self.healing_kits.cold) {
            let p = self
                .healing_kits
                .pending
                .as_mut()
                .ok_or("healing cold request missing")?;
            match result {
                Ok(PreparedUse::Redemption(reward)) => {
                    p.phase = Phase::Ready(Box::new(Some(HealingKitCommand::Redeem {
                        correlation: p.correlation,
                        context: p.context,
                        item: p.item,
                        item_revision: p.revision,
                        template: reward.source,
                        kind: reward.kind,
                        reward: Box::new(reward.item.clone()),
                    })));
                    p.reward = Some(reward);
                }
                Ok(PreparedUse::Key(profile)) => {
                    p.phase = Phase::Ready(Box::new(Some(HealingKitCommand::UseKey {
                        correlation: p.correlation,
                        context: p.context,
                        item: p.item,
                        item_revision: p.revision,
                        target: p.target,
                        profile,
                    })));
                }
                Ok(PreparedUse::Animated(profile, motion)) => {
                    p.vital = profile.vital;
                    p.scroll = profile.consumable.as_ref().and_then(|c| c.scroll.clone());
                    p.food = profile
                        .consumable
                        .as_ref()
                        .map(|food| (food.sound, profile.boost_value));
                    p.phase = Phase::Ready(Box::new(Some(HealingKitCommand::Use {
                        correlation: p.correlation,
                        context: p.context,
                        item: p.item,
                        item_revision: p.revision,
                        target: p.target,
                        patient: p.patient.map(|(_, binding)| binding),
                        profile,
                        motion,
                    })));
                }
                Err(error) => {
                    self.healing_kits.failures.insert(p.key, error);
                    p.phase = Phase::Rejected(bace_simulation::HealingKitError::Content);
                }
            }
        }
        if let Some(p) = self.healing_kits.pending.as_mut()
            && let Phase::Ready(command) = &mut p.phase
            && (p.lock_incarnation.is_some() || p.pet_give.is_some())
            && (!self.visibility.service.knows(p.key, p.target)
                || (p.lock_incarnation.is_some()
                    && self.visibility.service.lock_incarnation(p.target) != p.lock_incarnation)
                || (p.pet_give.is_some()
                    && (self.pets.give_message(p.target) != p.pet_give
                        || self.draining
                        || self
                            .sessions
                            .get(&p.key)
                            .is_none_or(|s| s.disconnected || s.terminated))))
        {
            if let Some(HealingKitCommand::PollPetGive { cancel, .. }) = command.as_mut() {
                *cancel = true;
            } else {
                p.phase = Phase::Rejected(bace_simulation::HealingKitError::UnsupportedTarget);
            }
        }
        if let Some(p) = self.healing_kits.pending.as_mut()
            && let Phase::Ready(command) = &mut p.phase
            && let Some(value) = command.take()
        {
            match self
                .simulation
                .input()
                .try_submit(Command::HealingKit(value))
            {
                Ok(()) => p.phase = Phase::Submitted,
                Err(TrySendError::Full(Command::HealingKit(value))) => **command = Some(value),
                Err(TrySendError::Disconnected(Command::HealingKit(value))) => {
                    **command = Some(value);
                    return Err("healing owner input closed".into());
                }
                Err(_) => return Err("healing command ownership".into()),
            }
        }
        let correlation = self.token()?;
        if let Err(error) = self.healing_kits.service.poll(
            &self.simulation.input(),
            &mut self.online_saves,
            &self.saves.handle,
            correlation,
        ) {
            let key = self
                .healing_kits
                .pending
                .as_ref()
                .map(|p| p.key)
                .ok_or("healing service blocked without request")?;
            if self
                .healing_kits
                .failures
                .get(&key)
                .is_none_or(|prior| prior != &error)
            {
                self.diagnostic(
                    "error",
                    "game.healing_kit_durability",
                    &format!("session {} generation {}: {error}", key.id, key.generation),
                );
            }
            self.healing_kits.failures.insert(key, error);
            return Ok(());
        }
        if let Some(completion) = self.healing_kits.service.take_completion() {
            let p = self
                .healing_kits
                .pending
                .as_mut()
                .ok_or("healing completion without request")?;
            if p.ticket
                .as_ref()
                .is_none_or(|ticket| ticket.operation != completion.ticket.operation)
            {
                return Err("healing completion operation mismatch".into());
            }
            p.completion = Some(completion);
            p.phase = Phase::Finished;
        }
        self.project_healing_kit_output()?;
        Ok(())
    }
}

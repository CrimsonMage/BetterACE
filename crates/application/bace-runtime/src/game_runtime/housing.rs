//! Receipt-gated retail Slumlord interaction and housing maintenance.
mod access;
mod allegiance;
mod books;
pub(super) mod containers;
mod deed;
mod finder;
mod hidden_hook;
mod roots;
pub(crate) use roots::bootstrap_container_roots;
mod maintenance;
pub(super) use save::load_source;
mod output;
mod save;
mod source;
#[cfg(test)]
pub(super) mod tests;

use super::*;
use crate::saves::{SaveFailure, SaveSubmitError, WriteOutcome};
use bace_gameplay_api::{ActionContext, CharacterBinding, HousingRequest as Request};
use bace_persistence::{HousingOperation, OperationOutcome, SaveSnapshot};
use bace_simulation::{
    Command, HousingAction, HousingCommand, HousingDecision, HousingEntry, HousingInteraction,
    HousingPaymentBinding, HousingRegistration, HousingTicket, InventoryTicket, PlayerReadSnapshot,
    PlayerSnapshotOperation, PlayerSnapshotOutcome, PlayerSnapshotRequest,
};
use bace_storage_codec::HouseSaveV3;
use bace_transport::ReceivedMessage;
use bace_types::EntityId;
use bace_wire::{GameActionEnvelope, opcode::GameActionType};
use std::sync::mpsc::TrySendError;

const MAX_PAYMENT_ITEMS: usize = 128;
const PUBLICATION_PREFIX: u64 = 0x4d00_0000_0000_0000;
const PUBLICATION_MASK: u64 = 0xff00_0000_0000_0000;

pub(super) struct HousingRuntime {
    books: BTreeMap<u16, books::Mounted>,
    pending: Option<Pending>,
    finder: finder::Finder,
    maintenance: maintenance::Maintenance,
    next_publication: u64,
}

struct Prepared {
    contents: Option<containers::Panel>,
    source: source::Source,
    house: HouseSaveV3,
    version: i64,
    owner_name: String,
    access: Option<access::Panel>,
    owner_lease: Option<bace_persistence::CharacterLease>,
    entry: HousingEntry,
}

#[derive(Clone)]
enum Mode {
    Container(EntityId, bool, Option<books::Read>),
    Profile(EntityId),
    Buy(EntityId, Vec<u32>),
    Rent(EntityId, Vec<u32>),
    Query,
    Access(bace_wire::HousingAction),
    Allegiance(allegiance::Action, Option<EntityId>),
    Abandon(Option<deed::Offer>),
    Due(EntityId),
}

impl Mode {
    fn crystal(&self) -> Option<EntityId> {
        match self {
            Self::Container(id, ..) | Self::Profile(id) | Self::Buy(id, _) | Self::Rent(id, _) => {
                Some(*id)
            }
            _ => None,
        }
    }

    fn payment_ids(&self) -> &[u32] {
        match self {
            Self::Buy(_, ids) | Self::Rent(_, ids) => ids,
            _ => &[],
        }
    }
}

struct Pending {
    notices: VecDeque<access::Notice>,
    container_open: Option<bool>,
    container_name: Option<String>,
    key: SessionKey,
    context: ActionContext,
    binding: CharacterBinding,
    mode: Mode,
    prepared: Option<Prepared>,
    ticket: Option<(Box<HousingTicket>, u64)>,
    inventory: Option<Box<(HousingPaymentBinding, InventoryTicket)>>,
    grants: Option<save::Grants>,
    operation: Option<HousingOperation>,
    committed: Vec<SaveSnapshot>,
    critical: bool,
    rejection: Option<bace_gameplay_api::HousingRejection>,
    failure: Option<String>,
    phase: Phase,
}

#[derive(Clone, Copy)]
enum Step {
    ResolveAllegiance,
    Enter,
    Prepare,
    Confirm,
    Reject,
}

enum Phase {
    Hook {
        index: Option<usize>,
        target_style: Option<u32>,
        quest_stamped: bool,
        cursor: usize,
        due: Option<std::time::Duration>,
    },
    Load(Job<Result<Prepared, String>>),
    Initialize,
    Initializing(Job<Result<OperationOutcome, SaveFailure>>),
    Send(Step, Box<HousingCommand>),
    Await(Step, u64),
    Grants(Job<Result<save::Grants, String>>),
    Barrier,
    Capture,
    Capturing(u64),
    Frozen(Arc<PlayerReadSnapshot>, u64),
    Save,
    Saving(Job<Result<OperationOutcome, SaveFailure>>),
    Retry {
        initializing: bool,
        after: tokio::time::Instant,
    },
    Output,
    Publishing(u64),
    Held(String),
}

impl HousingRuntime {
    pub(super) fn new() -> Self {
        Self {
            pending: None,
            books: BTreeMap::new(),
            finder: finder::Finder::default(),
            maintenance: maintenance::Maintenance::new(),
            next_publication: 0,
        }
    }
    pub(super) fn blocks(&self, key: SessionKey) -> bool {
        self.finder.blocks(key)
            || self
                .pending
                .as_ref()
                .is_some_and(|pending| pending.key == key)
    }
    pub(super) fn has_pending(&self) -> bool {
        self.pending.is_some() || self.maintenance.has_pending() || self.finder.busy()
    }
    pub(super) fn owns_capture(&self, outcome: &PlayerSnapshotOutcome) -> bool {
        self.pending.as_ref().is_some_and(
            |pending| matches!(pending.phase, Phase::Capturing(id) if id == outcome.correlation),
        )
    }
    pub(super) fn accept_capture(
        &mut self,
        outcome: PlayerSnapshotOutcome,
        unix: u64,
    ) -> Result<(), String> {
        let pending = self.pending.as_mut().ok_or("missing housing capture")?;
        pending.phase = match outcome.result {
            Ok(snapshot) => Phase::Frozen(snapshot, unix),
            Err(error) => pending.reject(format!("housing capture: {error:?}")),
        };
        Ok(())
    }
}

impl Pending {
    fn reject(&mut self, reason: String) -> Phase {
        self.failure = Some(reason);
        let Some((ticket, _)) = &self.ticket else {
            return Phase::Output;
        };
        send(
            Step::Reject,
            HousingAction::Reject {
                operation: ticket.operation,
                inventory: self.inventory.as_ref().map(|binding| binding.0.clone()),
            },
        )
    }

    fn enter(&self) -> Phase {
        let prepared = self.prepared.as_ref().expect("prepared housing request");
        send(
            Step::Enter,
            HousingAction::Enter(Box::new(prepared.entry.clone())),
        )
    }

    fn accept(
        &mut self,
        step: Step,
        result: Result<HousingDecision, bace_gameplay_api::HousingRejection>,
    ) -> Phase {
        match (step, result) {
            (
                Step::Enter,
                Ok(HousingDecision::HiddenHook {
                    index,
                    target_style,
                    cast: None,
                    quest_stamped,
                }),
            ) => Phase::Hook {
                index,
                target_style,
                quest_stamped,
                cursor: 0,
                due: None,
            },
            (
                Step::Enter,
                Ok(HousingDecision::HiddenCastRejected {
                    spell,
                    stage,
                    cause,
                }),
            ) => {
                self.rejection = Some(bace_gameplay_api::HousingRejection::Requirements);
                self.failure = Some(format!("hook spell {spell} {stage}: {cause:?}"));
                Phase::Output
            }
            (Step::Enter, Ok(HousingDecision::Container(open))) => {
                self.container_open = Some(open);
                Phase::Output
            }
            (
                Step::Enter,
                Ok(HousingDecision::Boot {
                    submitted,
                    busy,
                    offline,
                }),
            ) => {
                if let Some(panel) = self.prepared.as_mut().and_then(|p| p.access.as_mut()) {
                    panel.feedback = if busy > 0 {
                        Some(format!(
                            "Unable to move {busy} visitors from your property."
                        ))
                    } else if submitted > 0 {
                        None
                    } else if let Mode::Access(bace_wire::HousingAction::BootSpecificHouseGuest(
                        name,
                    )) = &self.mode
                    {
                        Some(if offline {
                            format!("{name} is not online.")
                        } else {
                            format!("{name} is not on your property.")
                        })
                    } else {
                        Some("There is no one else on your property.".into())
                    };
                }
                Phase::Output
            }
            (Step::Enter, Ok(HousingDecision::ApproachingDeed)) => {
                let Mode::Abandon(Some(offer)) = self.mode else {
                    return Phase::Held("unexpected deed approach".into());
                };
                send(
                    Step::Enter,
                    HousingAction::PollDeed {
                        context: self.context,
                        recipient: offer.recipient,
                        cancel: false,
                    },
                )
            }
            (Step::Enter, Ok(HousingDecision::Read)) => Phase::Output,
            (Step::Enter, Ok(HousingDecision::Reserved(ticket, revision))) => {
                self.ticket = Some((ticket, revision));
                Phase::Barrier
            }
            (Step::Prepare, Ok(HousingDecision::Prepared(inventory))) => {
                self.inventory = Some(inventory);
                Phase::Barrier
            }
            (Step::Confirm, Ok(HousingDecision::AccessEnforcementFailed(_))) => {
                if let Some(panel) = self.prepared.as_mut().and_then(|p| p.access.as_mut()) {
                    panel
                        .feedback
                        .get_or_insert_default()
                        .push_str(" Unable to move visitors from your property.");
                }
                Phase::Output
            }
            (Step::Confirm, Ok(HousingDecision::Boot { busy, .. })) => {
                if busy > 0
                    && let Some(panel) = self.prepared.as_mut().and_then(|p| p.access.as_mut())
                {
                    panel.feedback.get_or_insert_default().push_str(&format!(
                        " Unable to move {busy} visitors from your property."
                    ));
                }
                Phase::Output
            }
            (Step::Confirm | Step::Reject, Ok(HousingDecision::Finished)) => Phase::Output,
            (Step::Enter | Step::ResolveAllegiance, Err(error)) => {
                self.rejection = Some(error);
                self.failure = Some(format!("housing admission: {error:?}"));
                Phase::Output
            }
            (Step::Prepare, Err(error)) => self.reject(format!("housing payment: {error:?}")),
            (_, result) => Phase::Held(match result {
                Ok(_) => "unexpected housing result".to_owned(),
                Err(error) => format!("housing receipt rejected: {error:?}"),
            }),
        }
    }
}

impl GameRuntime {
    pub(super) fn handle_housing_message(
        &mut self,
        key: SessionKey,
        message: &ReceivedMessage,
    ) -> Result<inventory::InventoryIngress, String> {
        use inventory::InventoryIngress as I;
        let Ok(envelope) = GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
        else {
            return Ok(I::Unsupported);
        };
        let mode = if matches!(
            envelope.action,
            GameActionType::BookData | GameActionType::BookPageData
        ) {
            let Some(read) = self.mounted_read(key, &envelope)? else {
                return Ok(I::Unsupported);
            };
            Mode::Container(read.mounted.hook, false, Some(read))
        } else if matches!(
            envelope.action,
            GameActionType::Use | GameActionType::NoLongerViewingContents
        ) {
            let Ok(raw) = <[u8; 4]>::try_from(envelope.payload) else {
                return Ok(I::Unsupported);
            };
            let id = EntityId(u32::from_le_bytes(raw));
            if (0x7000_0000..0x8000_0000).contains(&id.0)
                && self.world.is_none()
                && self.world_job.is_some()
            {
                return Ok(I::Blocked);
            }
            if (0x7000_0000..0x8000_0000).contains(&id.0)
                && self
                    .world
                    .as_ref()
                    .and_then(|w| w.regions.world_item_source(id))
                    .is_some_and(|s| matches!(s.item.entity.state.weenie_type, 56 | 57))
            {
                Mode::Container(
                    id,
                    envelope.action == GameActionType::NoLongerViewingContents,
                    None,
                )
            } else if envelope.action == GameActionType::Use
                && save::is_authored_slumlord(&self.bootstrap.pack.generation, id)?
            {
                Mode::Profile(id)
            } else {
                return Ok(I::Unsupported);
            }
        } else if envelope.action == GameActionType::DoAllegianceHouseAction {
            Mode::Allegiance(allegiance::decode(envelope.payload)?, None)
        } else {
            use bace_wire::HousingAction as A;
            if !matches!(
                envelope.action,
                GameActionType::BuyHouse
                    | GameActionType::RentHouse
                    | GameActionType::HouseQuery
                    | GameActionType::ListAvailableHouses
                    | GameActionType::BootEveryone
                    | GameActionType::BootSpecificHouseGuest
                    | GameActionType::AbandonHouse
                    | GameActionType::QueryLord
                    | GameActionType::AddPermanentGuest
                    | GameActionType::RemovePermanentGuest
                    | GameActionType::RemoveAllPermanentGuests
                    | GameActionType::RequestFullGuestList
                    | GameActionType::SetOpenHouseStatus
                    | GameActionType::ChangeStoragePermission
                    | GameActionType::AddAllStoragePermission
                    | GameActionType::RemoveAllStoragePermission
                    | GameActionType::SetHooksVisibility
                    | GameActionType::ModifyAllegianceGuestPermission
                    | GameActionType::ModifyAllegianceStoragePermission
            ) {
                return Ok(I::Unsupported);
            }
            let request = bace_wire::HousingRequest::decode(
                envelope.action,
                envelope.payload,
                self.limits.message_bytes,
                1024,
                MAX_PAYMENT_ITEMS,
            )
            .map_err(|e| format!("housing request: {e:?}"))?;
            if request.trailing_bytes != 0 {
                return Err("housing request trailing bytes".into());
            }
            match request.action {
                A::BuyHouse { slumlord, items } => Mode::Buy(EntityId(slumlord), items),
                A::RentHouse { slumlord, items } => Mode::Rent(EntityId(slumlord), items),
                A::QueryLord(slumlord) => Mode::Profile(EntityId(slumlord)),
                A::HouseQuery => Mode::Query,
                A::AbandonHouse => Mode::Abandon(None),
                action => Mode::Access(action),
            }
        };
        let Some(session) = self.sessions.get(&key) else {
            return Ok(I::Unsupported);
        };
        let Some(loading) = &session.loading else {
            return Ok(I::Unsupported);
        };
        let binding = loading.loaded.binding;
        if self.housing.has_pending()
            || !self.players.entered(binding.actor)
            || self
                .bootstrap
                .save_pressure
                .load(std::sync::atomic::Ordering::Acquire)
        {
            return Ok(I::Blocked);
        }
        if session.terminated
            || session.disconnected
            || session.account.id != binding.account
            || key.generation != binding.session.0
        {
            return Ok(I::Blocked);
        }
        if let Mode::Access(bace_wire::HousingAction::ListAvailableHouses(kind)) = mode {
            self.start_house_finder(key, binding, kind);
            return Ok(I::Accepted);
        }
        if mode.crystal().is_some() && self.world.is_none() {
            return Ok(I::Blocked);
        }
        if mode
            .crystal()
            .is_some_and(|crystal| !self.visibility.service.knows(key, crystal))
        {
            self.begin_housing(key, binding, message.sequence, mode);
            let pending = self
                .housing
                .pending
                .as_mut()
                .expect("new denied housing request");
            pending.phase = pending.reject("Slumlord is outside the admitted view".into());
        } else {
            self.begin_housing(key, binding, message.sequence, mode);
        }
        Ok(I::Accepted)
    }

    fn begin_housing(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        sequence: u32,
        mode: Mode,
    ) {
        let context = ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence,
        };
        let generation = mode
            .crystal()
            .and_then(|target| {
                self.world
                    .as_ref()?
                    .regions
                    .prepared_region(((target.0 >> 12) & 0xffff) as u16)
            })
            .map_or_else(
                || self.bootstrap.pack.generation.clone(),
                |region| region.generation.clone(),
            );
        let store = self.bootstrap.store.clone();
        let now = self
            .clock
            .unix_millis
            .saturating_add(self.last_elapsed.as_millis() as u64)
            / 1000;
        let previous_purchase = self
            .online_saves
            .baseline(binding.actor.0)
            .map_or(0, |(player, _, _)| {
                source::int(&player.player.entity.state, 199)
            });
        let owned = if mode.payment_ids().is_empty() && !matches!(mode, Mode::Abandon(_)) {
            vec![]
        } else {
            self.online_saves.inventory_baselines(binding.actor.0)
        };
        let job = save::load(
            store,
            generation,
            context,
            mode.clone(),
            now as i64,
            previous_purchase,
            owned,
        );
        // Only choose the preparation path here. The simulation checks
        // the exact staff session again before allowing the container view.
        let staff_view = matches!(mode, Mode::Container(_, false, None))
            && self
                .visibility
                .service
                .ignores_house_barriers(binding.actor, key.generation);
        let contents = if let Mode::Container(id, false, _) = mode {
            Some((
                containers::Panel::capture(self, id),
                self.bootstrap.assets.clone(),
            ))
        } else {
            None
        };
        let read = match mode {
            Mode::Container(_, _, read) => read,
            _ => None,
        };
        let job = async move {
            let mut prepared = job.await?;
            if let Some((panel, manifest)) = contents {
                let panel = panel?;
                if !staff_view
                    && !prepared.entry.registration.state.hooks_visible
                    && let HousingInteraction::Container(hook, false) = prepared.entry.interaction
                    && matches!(hook.kind, bace_simulation::HouseContainerKind::Hook { .. })
                {
                    if let Some(read) = read {
                        let [child] = panel.children.as_slice() else {
                            return Err("mounted book removed".into());
                        };
                        let entity = &child.item.entity;
                        if !read.mounted.current(
                            &prepared.entry.registration.state,
                            hook.id,
                            EntityId(entity.object_id),
                            entity.mutation_revision,
                            entity.state.weenie_type,
                        ) {
                            return Err("stale mounted book".into());
                        }
                    }
                    prepared.entry.interaction =
                        hidden_hook::prepare(&prepared.source, hook, &panel, manifest).await?;
                } else {
                    if read.is_some() {
                        return Err("book is no longer mounted for reading".into());
                    }
                    prepared.contents = Some(panel.prepare(manifest).await?);
                }
            }
            Ok(prepared)
        };
        let container_name = if let Mode::Container(id, false, _) = mode {
            self.visibility
                .service
                .registered_object_description(id)
                .map(|d| d.game.name.clone())
        } else {
            None
        };
        let phase = if matches!(mode, Mode::Allegiance(..)) {
            send(
                Step::ResolveAllegiance,
                HousingAction::ResolveAllegiance(context),
            )
        } else {
            Phase::Load(Box::pin(job))
        };
        self.housing.pending = Some(Pending {
            container_name,
            notices: VecDeque::new(),
            container_open: None,
            key,
            context,
            binding,
            mode,
            prepared: None,
            ticket: None,
            inventory: None,
            grants: None,
            operation: None,
            committed: vec![],
            critical: false,
            rejection: None,
            failure: None,
            phase,
        });
    }

    pub(super) fn poll_housing(&mut self, unix: u64) -> Result<(), String> {
        if self.housing.finder.busy() {
            return self.poll_house_finder();
        }
        let Some(mut work) = self.housing.pending.take() else {
            return self.poll_house_maintenance(unix);
        };
        match self.advance_housing(&mut work) {
            Ok(true) => Ok(()),
            Ok(false) => {
                self.housing.pending = Some(work);
                Ok(())
            }
            Err(error) => {
                self.housing.pending = Some(work);
                Err(error)
            }
        }
    }

    fn advance_housing(&mut self, work: &mut Pending) -> Result<bool, String> {
        if let Phase::Hook { quest_stamped, .. } = &mut work.phase {
            if *quest_stamped {
                self.online_saves
                    .mark_dirty(work.binding.actor.0, self.last_elapsed)?;
                *quest_stamped = false;
            }
            return self.publish_hidden_hook(work);
        }
        if matches!(work.phase, Phase::Output | Phase::Publishing(_)) {
            return self.publish_housing(work);
        }
        let phase = std::mem::replace(
            &mut work.phase,
            Phase::Held("housing transition held".into()),
        );
        work.phase = match phase {
            Phase::Load(mut job) => match poll_job(&mut job) {
                None => Phase::Load(job),
                Some(Err(error)) => work.reject(error),
                Some(Ok(prepared)) => {
                    let version = prepared.version;
                    work.prepared = Some(prepared);
                    if matches!(work.mode, Mode::Buy(..)) && version == 0 {
                        Phase::Initialize
                    } else {
                        work.enter()
                    }
                }
            },
            Phase::Initialize => {
                if work.operation.is_none() {
                    work.operation = Some(save::initialize(
                        work.prepared.as_ref().expect("housing source"),
                    )?);
                }
                self.submit_housing_save(work, true)?
            }
            Phase::Initializing(mut job) => match poll_job(&mut job) {
                None => Phase::Initializing(job),
                Some(Ok(receipt)) => {
                    let _ = save::committed(
                        work.operation.as_ref().expect("housing init operation"),
                        &receipt,
                    )?;
                    work.operation = None;
                    work.prepared.as_mut().expect("housing source").version = 1;
                    work.enter()
                }
                Some(Err(error)) => save_failure(work, error, true),
            },
            Phase::Send(step, mut command) => {
                if let Mode::Abandon(Some(offer)) = work.mode
                    && matches!(step, Step::Enter)
                    && (self.draining
                        || !self.visibility.service.knows(work.key, offer.recipient)
                        || self
                            .sessions
                            .get(&work.key)
                            .is_none_or(|session| session.disconnected || session.terminated))
                {
                    if let HousingAction::PollDeed { cancel, .. } = &mut command.action {
                        *cancel = true;
                    } else {
                        work.rejection = Some(bace_gameplay_api::HousingRejection::OutOfRange);
                        work.phase = work.reject("deed approach cancelled".into());
                        return Ok(false);
                    }
                }
                let correlation = self.token()?;
                command.correlation = correlation;
                match self
                    .simulation
                    .input()
                    .try_submit(Command::Housing(command))
                {
                    Ok(()) => Phase::Await(step, correlation),
                    Err(TrySendError::Full(Command::Housing(command))) => {
                        Phase::Send(step, command)
                    }
                    Err(TrySendError::Full(_)) => {
                        Phase::Held("housing command ownership mismatch".into())
                    }
                    Err(TrySendError::Disconnected(_)) => {
                        Phase::Held("housing simulation disconnected".into())
                    }
                }
            }
            Phase::Await(step, correlation) => {
                match self.simulation.housing_outcomes().try_recv() {
                    Ok(outcome) if outcome.correlation == correlation => {
                        if let (
                            Step::ResolveAllegiance,
                            Ok(HousingDecision::AllegianceMonarch(monarch)),
                            Mode::Allegiance(_, owner),
                        ) = (step, &outcome.result, &mut work.mode)
                        {
                            *owner = Some(*monarch);
                            Phase::Load(Box::pin(save::load(
                                self.bootstrap.store.clone(),
                                self.bootstrap.pack.generation.clone(),
                                work.context,
                                work.mode.clone(),
                                0,
                                0,
                                vec![],
                            )))
                        } else {
                            work.accept(step, outcome.result)
                        }
                    }
                    Ok(_) => Phase::Held("unexpected housing correlation".into()),
                    Err(std::sync::mpsc::TryRecvError::Empty) => Phase::Await(step, correlation),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        Phase::Held("housing result channel closed".into())
                    }
                }
            }
            Phase::Grants(mut job) => match poll_job(&mut job) {
                None => Phase::Grants(job),
                Some(Err(error)) => work.reject(error),
                Some(Ok(grants)) => {
                    let (ticket, _) = work.ticket.as_ref().expect("housing ticket");
                    let action = HousingAction::Prepare {
                        operation: ticket.operation,
                        grants: grants.prepared.clone(),
                    };
                    work.grants = Some(grants);
                    send(Step::Prepare, action)
                }
            },
            Phase::Barrier => {
                let (ticket, _) = work.ticket.as_ref().expect("housing ticket");
                if work.inventory.is_none()
                    && (matches!(work.mode, Mode::Buy(..) | Mode::Rent(..))
                        || !ticket.proposal.payments.is_empty())
                {
                    let manifest = self.bootstrap.assets.clone();
                    let store = self.bootstrap.store.clone();
                    let generation = work
                        .prepared
                        .as_ref()
                        .expect("housing source")
                        .source
                        .generation
                        .clone();
                    let ticket = (**ticket).clone();
                    Phase::Grants(Box::pin(save::prepare_grants(
                        store, manifest, generation, ticket,
                    )))
                } else if self.online_saves.critical_ready(&[work.context.actor.0])? {
                    self.online_saves.begin_critical(&[work.context.actor.0])?;
                    work.critical = true;
                    Phase::Capture
                } else {
                    Phase::Barrier
                }
            }
            Phase::Capture => {
                let correlation = self.token()?;
                let (ticket, revision) = work.ticket.as_ref().expect("housing capture ticket");
                let request = PlayerSnapshotRequest {
                    correlation,
                    binding: work.binding,
                    operation: Some((
                        PlayerSnapshotOperation::Housing(ticket.operation),
                        *revision,
                    )),
                };
                match self
                    .simulation
                    .input()
                    .try_submit(Command::PlayerSnapshot(request))
                {
                    Ok(()) => Phase::Capturing(correlation),
                    Err(TrySendError::Full(_)) => Phase::Capture,
                    Err(TrySendError::Disconnected(_)) => {
                        Phase::Held("housing capture disconnected".into())
                    }
                }
            }
            Phase::Frozen(snapshot, unix) => {
                match save::freeze(work, &self.online_saves, &snapshot, unix) {
                    Ok(op) => {
                        work.operation = Some(op);
                        if let Err(error) = self.preflight_housing(work) {
                            work.reject(error)
                        } else {
                            Phase::Save
                        }
                    }
                    Err(error) => work.reject(error),
                }
            }
            Phase::Save => self.submit_housing_save(work, false)?,
            Phase::Saving(mut job) => match poll_job(&mut job) {
                None => Phase::Saving(job),
                Some(Err(error)) => save_failure(work, error, false),
                Some(Ok(receipt)) => {
                    let op = work.operation.as_ref().expect("housing save operation");
                    work.committed = save::committed(op, &receipt)?;
                    send(Step::Confirm, save::confirm(work)?)
                }
            },
            Phase::Retry {
                initializing,
                after,
            } if tokio::time::Instant::now() >= after => {
                self.submit_housing_save(work, initializing)?
            }
            Phase::Held(error) => {
                work.phase = Phase::Held(error.clone());
                return Err(error);
            }
            other => other,
        };
        Ok(false)
    }

    fn submit_housing_save(&self, work: &Pending, initializing: bool) -> Result<Phase, String> {
        let operation = work
            .operation
            .as_ref()
            .ok_or("missing exact housing save")?;
        match self.saves.handle.try_housing_operation(operation) {
            Ok(ticket) => {
                let job: Job<_> = Box::pin(await_save(ticket));
                Ok(if initializing {
                    Phase::Initializing(job)
                } else {
                    Phase::Saving(job)
                })
            }
            Err(SaveSubmitError::Full) => Ok(if initializing {
                Phase::Initialize
            } else {
                Phase::Save
            }),
            Err(error) => Ok(Phase::Held(format!("housing save admission: {error}"))),
        }
    }
}

async fn await_save(ticket: crate::saves::SaveTicket) -> Result<OperationOutcome, SaveFailure> {
    let unavailable = || SaveFailure::Storage {
        uncertain: true,
        message: "housing save reply unavailable".into(),
    };
    match ticket.await.map_err(|_| unavailable())?.result? {
        WriteOutcome::Valuable(outcome) => Ok(outcome),
        _ => Err(unavailable()),
    }
}

fn send(step: Step, action: HousingAction) -> Phase {
    Phase::Send(
        step,
        Box::new(HousingCommand {
            correlation: 0,
            action,
        }),
    )
}

fn save_failure(work: &mut Pending, error: SaveFailure, initializing: bool) -> Phase {
    if matches!(
        error,
        SaveFailure::Storage {
            uncertain: false,
            ..
        }
    ) {
        work.reject(format!("housing operation rolled back: {error}"))
    } else {
        Phase::Retry {
            initializing,
            after: tokio::time::Instant::now() + Duration::from_secs(2),
        }
    }
}

fn poll_job<T>(job: &mut Job<T>) -> Option<T> {
    match job.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

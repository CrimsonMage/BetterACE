//! Movement and melee offers driven only by the standalone server's wire output.
use super::object_header;
use super::plan::EncounterAnchor;
#[cfg(test)]
mod loot_tests;
mod witnesses;
use bace_wire::{
    GameEventEnvelope, MovementEpochs, PositionUpdate, Reader, WirePosition, Writer,
    opcode::{GameActionType, GameEventType, GameMessageOpcode as Op},
};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};
pub(in crate::game_runtime::tests::entered) use witnesses::MovementWitnesses;

const GOLEM: &str = "Sparring Golem";
const SPARRING_GOLEM: u32 = 12698;
const ACADEMY_TOKEN: u32 = 12709;
const PRACTICE_CELL: u32 = 0x026c;
const LOOT_RECEIPT_LIMIT: Duration = Duration::from_secs(12);
const POSITION_PERIOD: Duration = Duration::from_millis(950);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Other,
    Movement,
    Combat,
}

#[derive(Clone, Copy, Debug)]
enum Denial {
    Error { code: u32, sequence: u32 },
    Rights,
    InUse,
}

fn denial_text(text: &str) -> Option<Denial> {
    match text {
        "You do not yet have the right to loot the Corpse of Sparring Golem." => {
            Some(Denial::Rights)
        }
        "The Corpse of Sparring Golem is already in use by someone else!" => Some(Denial::InUse),
        _ => None,
    }
}

#[derive(Clone, Copy, Default)]
enum Loot {
    #[default]
    Idle,
    CancelAttack,
    LeaveCombat,
    Recover {
        until: Duration,
    },
    Opening {
        corpse: u32,
        denial: Option<Denial>,
        began: Instant,
        late: bool,
    },
    Ready {
        corpse: u32,
        item: u32,
        listed: Instant,
    },
    Taking {
        corpse: u32,
        item: u32,
        began: Instant,
        late: bool,
    },
    Close {
        corpse: u32,
    },
}

#[derive(Default)]
pub(super) struct Stats {
    pub(super) movement_offers: usize,
    pub(super) movement_sent: usize,
    pub(super) movement_updates: usize,
    pub(super) autonomous_position_offers: usize,
    pub(super) autonomous_position_sent: usize,
    pub(super) attack_offers: usize,
    pub(super) attack_sent: usize,
    pub(super) attack_responses: usize,
    pub(super) retaliations: usize,
    pub(super) kill_notices: usize,
    pub(super) open_offers: usize,
    pub(super) open_sent: usize,
    pub(super) open_receipts: usize,
    pub(super) unexpected_contents: usize,
    pub(super) unidentified_tokens: usize,
    pub(super) open_rejections: usize,
    pub(super) open_timeouts: usize,
    pub(super) take_offers: usize,
    pub(super) take_sent: usize,
    pub(super) take_sent_during_drain: usize,
    pub(super) take_receipts: usize,
    pub(super) take_rejections: usize,
    pub(super) take_timeouts: usize,
}

pub(super) struct Gameplay {
    role: Role,
    encounter: Option<EncounterAnchor>,
    next: Duration,
    next_position: Duration,
    pose: Option<WirePosition>,
    anchor: Option<WirePosition>,
    last_prediction: Option<Duration>,
    offset: f32,
    epochs: Option<MovementEpochs>,
    forward: bool,
    movement_origin: Option<WirePosition>,
    combat: bool,
    loot: Loot,
    golems: BTreeSet<u32>,
    golems_in_other_cells: usize,
    golems_without_pose: usize,
    nearby_corpses: BTreeSet<u32>,
    attempted_corpses: BTreeSet<u32>,
    known_tokens: BTreeSet<u32>,
    pub(super) targets: BTreeSet<u32>,
    pub(super) corpses: BTreeSet<u32>,
    pub(super) stats: Stats,
    pub(super) looted: Vec<(u32, u32)>,
}

impl Gameplay {
    pub(super) fn new(index: usize, combat: bool, encounter: Option<EncounterAnchor>) -> Self {
        let role = match index % 4 {
            0 if combat => Role::Combat,
            2 => Role::Movement,
            _ => Role::Other,
        };
        Self {
            role,
            encounter,
            next: Duration::from_millis((index as u64 * 97) % 990),
            next_position: Duration::MAX,
            pose: None,
            anchor: None,
            last_prediction: None,
            offset: 0.0,
            epochs: None,
            forward: false,
            movement_origin: None,
            combat: false,
            loot: Loot::Idle,
            golems: BTreeSet::new(),
            golems_in_other_cells: 0,
            golems_without_pose: 0,
            nearby_corpses: BTreeSet::new(),
            attempted_corpses: BTreeSet::new(),
            known_tokens: BTreeSet::new(),
            targets: BTreeSet::new(),
            corpses: BTreeSet::new(),
            stats: Stats::default(),
            looted: Vec::new(),
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.role != Role::Movement || self.pose.zip(self.epochs).is_some()
    }

    pub(super) fn encounter_ready(&self) -> bool {
        self.role != Role::Combat || !self.golems.is_empty()
    }

    pub(super) fn encounter_status(&self) -> Option<String> {
        (self.role == Role::Combat).then(|| {
            format!(
                "actor_cell={:?} authored_encounter={:?} eligible={} other_anchor_observations={} missing_pose_observations={}",
                self.pose.map(|pose| pose.cell),
                self.encounter.map(|encounter| encounter.authored),
                self.golems.len(),
                self.golems_in_other_cells,
                self.golems_without_pose,
            )
        })
    }

    pub(super) fn loot_pending(&self) -> bool {
        matches!(
            self.loot,
            Loot::Opening { .. } | Loot::Ready { .. } | Loot::Taking { .. } | Loot::Close { .. }
        )
    }

    pub(super) fn drain_loot(
        &mut self,
        actor: u32,
        elapsed: Duration,
    ) -> Option<(GameActionType, Vec<u8>)> {
        self.check_loot_deadline();
        match self.loot {
            Loot::Ready { .. } => {
                let action = self.loot_offer(actor, elapsed);
                self.stats.take_sent_during_drain += usize::from(action.is_some());
                action
            }
            Loot::Close { .. } => self.loot_offer(actor, elapsed),
            _ => None,
        }
    }

    pub(super) fn check_loot_deadline(&mut self) {
        if let Loot::Ready {
            corpse,
            item,
            listed,
        } = self.loot
            && !self.known_tokens.contains(&item)
            && listed.elapsed() >= LOOT_RECEIPT_LIMIT
        {
            self.stats.unidentified_tokens += 1;
            self.loot = Loot::Close { corpse };
        }
        let (began, late, count) = match &mut self.loot {
            Loot::Opening { began, late, .. } => (began, late, &mut self.stats.open_timeouts),
            Loot::Taking { began, late, .. } => (began, late, &mut self.stats.take_timeouts),
            _ => return,
        };
        if !*late && began.elapsed() >= LOOT_RECEIPT_LIMIT {
            *late = true;
            *count += 1;
        }
    }

    pub(super) fn observe(&mut self, actor: u32, bytes: &[u8]) {
        self.check_loot_deadline();
        let mut input = Reader::new(bytes);
        match input.u32().map(Op) {
            Ok(Op::ObjectCreate) => {
                if let Some(object) = object_header::created(bytes) {
                    self.observe_created(actor, &object);
                }
            }
            Ok(Op::ServerMessage) => {
                if let Loot::Opening { denial, .. } = &mut self.loot
                    && let Ok(text) = input.string16(256)
                    && input.u32() == Ok(0)
                    && input.remaining() == 0
                    && let Some(reason) = denial_text(&text)
                {
                    *denial = Some(reason);
                }
            }
            Ok(Op::ObjectDelete) if self.role == Role::Combat => {
                if let Ok(id) = input.u32() {
                    self.golems.remove(&id);
                    self.nearby_corpses.remove(&id);
                    self.known_tokens.remove(&id);
                }
            }
            Ok(Op::UpdatePosition) if self.role == Role::Movement => {
                if let Ok(update) = PositionUpdate::decode(bytes)
                    && update.object_id == actor
                {
                    self.observe_position(update);
                }
            }
            Ok(Op::Motion) if self.role == Role::Movement => self.observe_motion(actor, input),
            Ok(Op::GameEvent) if self.role == Role::Combat => self.observe_combat(actor, bytes),
            _ => {}
        }
    }

    pub(super) fn observe_created(&mut self, actor: u32, object: &object_header::CreatedObject) {
        if self.role == Role::Movement && object.id == actor && object.pose.is_some() {
            self.pose = object.pose;
            self.anchor = object.pose;
            self.offset = 0.0;
            self.epochs = Some(MovementEpochs {
                instance: object.instance,
                server_control: object.server_control,
                teleport: object.teleport,
                force_position: object.force_position,
            });
        }
        if self.role != Role::Combat {
            return;
        }
        if object.id == actor {
            self.pose = object.pose;
        }
        if object.class == ACADEMY_TOKEN {
            self.known_tokens.insert(object.id);
        }
        if object.class == SPARRING_GOLEM {
            match object.pose {
                Some(pose) if self.at_encounter(pose, 0.25) => {
                    self.golems.insert(object.id);
                }
                Some(_) => self.golems_in_other_cells += 1,
                None => self.golems_without_pose += 1,
            }
        }
        if object.name == "Corpse of Sparring Golem" {
            self.corpses.insert(object.id);
            if object.pose.is_some_and(|pose| self.at_encounter(pose, 4.0)) {
                self.nearby_corpses.insert(object.id);
            }
        }
    }

    fn at_encounter(&self, pose: WirePosition, radius: f32) -> bool {
        let Some(anchor) = self.encounter else {
            return pose.cell & 0xffff == PRACTICE_CELL;
        };
        let x = pose.origin[0] - anchor.origin[0];
        let y = pose.origin[1] - anchor.origin[1];
        pose.cell == anchor.cell && x * x + y * y <= radius * radius
    }

    fn observe_position(&mut self, update: PositionUpdate) {
        let position = update.pack.position;
        self.pose = Some(position);
        if let Some(epochs) = self.epochs.as_mut() {
            epochs.instance = update.pack.instance_sequence;
            epochs.teleport = update.pack.teleport_sequence;
            epochs.force_position = update.pack.force_position_sequence;
        }
        if self.movement_origin.is_some_and(|origin| {
            let x = position.origin[0] - origin.origin[0];
            let y = position.origin[1] - origin.origin[1];
            position.cell >> 16 == origin.cell >> 16 && x * x + y * y >= 0.12 * 0.12
        }) {
            self.movement_origin = None;
            self.stats.movement_updates += 1;
        }
    }

    fn observe_motion(&mut self, actor: u32, mut input: Reader<'_>) {
        if input.u32() != Ok(actor) {
            return;
        }
        let (Ok(instance), Ok(_movement), Ok(server_control)) =
            (input.u16(), input.u16(), input.u16())
        else {
            return;
        };
        if let Some(epochs) = self.epochs.as_mut()
            && instance == epochs.instance
        {
            epochs.server_control = server_control;
        }
    }

    fn observe_combat(&mut self, actor: u32, bytes: &[u8]) {
        let Ok(event) = GameEventEnvelope::decode(bytes, 4096) else {
            return;
        };
        if event.object_id != actor {
            return;
        }
        self.observe_loot(actor, &event);
        let first = Reader::new(event.payload).string16(256);
        match event.event {
            GameEventType::AttackerNotification | GameEventType::EvasionAttackerNotification
                if first.as_deref() == Ok(GOLEM) =>
            {
                self.stats.attack_responses += 1
            }
            GameEventType::DefenderNotification | GameEventType::EvasionDefenderNotification
                if first.as_deref() == Ok(GOLEM) =>
            {
                self.stats.retaliations += 1
            }
            GameEventType::KillerNotification if first.is_ok_and(|text| text.contains(GOLEM)) => {
                self.stats.kill_notices += 1;
                if matches!(self.loot, Loot::Idle) {
                    self.loot = Loot::CancelAttack;
                }
            }
            _ => {}
        }
    }

    fn observe_loot(&mut self, actor: u32, event: &GameEventEnvelope<'_>) {
        let mut payload = Reader::new(event.payload);
        match (self.loot, event.event) {
            (Loot::Opening { corpse, .. }, GameEventType::ViewContents)
                if payload.u32() == Ok(corpse) =>
            {
                let Ok(count) = payload.u32() else { return };
                if count > 1024 || payload.remaining() != count as usize * 8 {
                    return;
                }
                self.stats.open_receipts += 1;
                self.loot = if count == 1 {
                    Loot::Ready {
                        corpse,
                        item: payload.u32().unwrap(),
                        listed: Instant::now(),
                    }
                } else {
                    self.stats.unexpected_contents += 1;
                    Loot::Close { corpse }
                };
            }
            // A failed Use can finish with UseDone(0) after the actual error.
            // Only one Use is outstanding. A bare success without ViewContents
            // must still reach the existing deadline.
            (Loot::Opening { .. }, GameEventType::WeenieError) => {
                if let Ok(code @ (2 | 29 | 55 | 57 | 61)) = payload.u32()
                    && payload.remaining() == 0
                    && let Loot::Opening { denial, .. } = &mut self.loot
                {
                    *denial = Some(Denial::Error {
                        code,
                        sequence: event.sequence,
                    });
                }
            }
            (Loot::Opening { .. }, GameEventType::CommunicationTransientString) => {
                if let Ok(text) = payload.string16(256)
                    && payload.remaining() == 0
                    && let Some(reason) = denial_text(&text)
                    && let Loot::Opening { denial, .. } = &mut self.loot
                {
                    *denial = Some(reason);
                }
            }
            (Loot::Opening { corpse, denial, .. }, GameEventType::UseDone) => {
                let Ok(result) = payload.u32() else { return };
                if payload.remaining() != 0 {
                    return;
                }
                let reason = match denial {
                    _ if result != 0 => result.to_string(),
                    Some(Denial::Error { code, sequence })
                        if event.sequence == sequence.wrapping_add(1) =>
                    {
                        code.to_string()
                    }
                    Some(Denial::Rights) => "rights".into(),
                    Some(Denial::InUse) => "in_use".into(),
                    _ => return,
                };
                eprintln!(
                    "comparison corpse_open_denied actor={actor} corpse={corpse} reason={reason}"
                );
                self.stats.open_rejections += 1;
                self.loot = Loot::Close { corpse };
            }
            (Loot::Taking { corpse, item, .. }, GameEventType::InventoryPutObjInContainer)
                if payload.u32() == Ok(item) && payload.u32() == Ok(actor) =>
            {
                self.stats.take_receipts += 1;
                self.looted.push((item, actor));
                self.loot = Loot::Close { corpse };
            }
            (Loot::Taking { corpse, item, .. }, GameEventType::InventoryServerSaveFailed)
                if payload.u32() == Ok(item) =>
            {
                self.stats.take_rejections += 1;
                self.loot = Loot::Close { corpse };
            }
            _ => {}
        }
    }

    pub(super) fn offer(
        &mut self,
        actor: u32,
        elapsed: Duration,
    ) -> Option<(GameActionType, Vec<u8>)> {
        self.check_loot_deadline();
        if !matches!(self.loot, Loot::Idle) {
            return self.loot_offer(actor, elapsed);
        }
        match self.role {
            Role::Movement => self.movement_offer(elapsed),
            Role::Combat if elapsed >= self.next => self.combat_offer(elapsed),
            _ => None,
        }
    }

    fn loot_offer(&mut self, actor: u32, elapsed: Duration) -> Option<(GameActionType, Vec<u8>)> {
        let (action, payload) = match self.loot {
            Loot::CancelAttack => {
                self.loot = Loot::LeaveCombat;
                (GameActionType::CancelAttack, Vec::new())
            }
            Loot::LeaveCombat => {
                self.combat = false;
                self.loot = Loot::Recover {
                    until: elapsed + Duration::from_secs(2),
                };
                (
                    GameActionType::ChangeCombatMode,
                    1_u32.to_le_bytes().to_vec(),
                )
            }
            Loot::Recover { until } if elapsed >= until => {
                let corpse = *self
                    .nearby_corpses
                    .iter()
                    .rev()
                    .find(|id| !self.attempted_corpses.contains(*id))?;
                self.attempted_corpses.insert(corpse);
                self.stats.open_offers += 1;
                self.stats.open_sent += 1;
                self.loot = Loot::Opening {
                    corpse,
                    denial: None,
                    began: Instant::now(),
                    late: false,
                };
                (GameActionType::Use, corpse.to_le_bytes().to_vec())
            }
            Loot::Ready { corpse, item, .. } if self.known_tokens.contains(&item) => {
                self.stats.take_offers += 1;
                self.stats.take_sent += 1;
                self.loot = Loot::Taking {
                    corpse,
                    item,
                    began: Instant::now(),
                    late: false,
                };
                let mut payload = Writer::new();
                payload.u32(item);
                payload.u32(actor);
                payload.u32(0);
                (GameActionType::PutItemInContainer, payload.into_bytes())
            }
            Loot::Close { corpse } => {
                self.loot = Loot::Idle;
                (
                    GameActionType::NoLongerViewingContents,
                    corpse.to_le_bytes().to_vec(),
                )
            }
            _ => return None,
        };
        Some((action, payload))
    }

    fn movement_offer(&mut self, elapsed: Duration) -> Option<(GameActionType, Vec<u8>)> {
        let turn_due = elapsed >= self.next;
        if !turn_due && elapsed < self.next_position {
            return None;
        }
        if turn_due {
            self.stats.movement_offers += 1;
        } else {
            self.stats.autonomous_position_offers += 1;
            self.next_position = elapsed + POSITION_PERIOD;
        }
        let (pose, epochs) = self.pose.zip(self.epochs)?;
        let predicted = self.predict_position(pose, elapsed);
        let mut payload = Writer::new();
        if !turn_due {
            self.stats.autonomous_position_sent += 1;
            write_observation(&mut payload, predicted, epochs);
            return Some((GameActionType::AutonomousPosition, payload.into_bytes()));
        }
        if self.next_position == Duration::MAX {
            self.next_position = elapsed + Duration::from_millis(650);
        }
        self.forward = !self.forward;
        self.next = elapsed + Duration::from_millis(if self.forward { 390 } else { 600 });
        self.stats.movement_sent += 1;
        self.movement_origin = Some(pose);
        payload.u32(0x6); // RawMotionState includes style and forward command.
        payload.u32(0x8000_003d);
        payload.u32(if self.forward {
            0x4500_0005
        } else {
            0x4500_0006
        });
        write_observation(&mut payload, predicted, epochs);
        Some((GameActionType::MoveToState, payload.into_bytes()))
    }

    fn predict_position(&mut self, pose: WirePosition, elapsed: Duration) -> WirePosition {
        let previous = self.last_prediction.replace(elapsed).unwrap_or(elapsed);
        let Some(mut anchor) = self.anchor else {
            return pose;
        };
        // Keep the loop inside the seeded hall. Recover the anchor if the
        // server corrects the client outside the predicted short segment.
        if pose.cell != anchor.cell || witnesses::horizontal_distance_squared(pose, anchor) > 1.0 {
            self.anchor = Some(pose);
            self.offset = 0.0;
            return pose;
        }
        let seconds = elapsed.saturating_sub(previous).as_secs_f32();
        let speed = if self.forward {
            0.55 / 0.39
        } else {
            -0.55 / 0.60
        };
        self.offset = (self.offset + speed * seconds).clamp(0.0, 0.55);
        let [w, x, y, z] = anchor.rotation;
        anchor.origin[0] += self.offset * (2.0 * x * y - 2.0 * w * z);
        anchor.origin[1] += self.offset * (1.0 - 2.0 * (x * x + z * z));
        anchor
    }

    fn combat_offer(&mut self, elapsed: Duration) -> Option<(GameActionType, Vec<u8>)> {
        if !self.combat {
            self.combat = true;
            self.next = elapsed + Duration::from_millis(800);
            return Some((
                GameActionType::ChangeCombatMode,
                2_u32.to_le_bytes().to_vec(),
            ));
        }
        self.stats.attack_offers += 1;
        self.next = elapsed + Duration::from_secs(4);
        let target = *self.golems.first()?;
        self.stats.attack_sent += 1;
        self.targets.insert(target);
        let mut payload = Writer::new();
        payload.u32(target);
        payload.u32(2); // Medium attack height.
        payload.u32(0.5_f32.to_bits());
        Some((GameActionType::TargetedMeleeAttack, payload.into_bytes()))
    }
}

fn write_observation(payload: &mut Writer, pose: WirePosition, epochs: MovementEpochs) {
    pose.write(payload);
    for value in [
        epochs.instance,
        epochs.server_control,
        epochs.teleport,
        epochs.force_position,
    ] {
        payload.u16(value);
    }
    payload.bytes(&[1, 0, 0, 0]);
}

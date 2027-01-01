//! Client-side action and receipt helpers for the mixed UDP workload.
use super::super::{GameRuntime, SessionKey, client::Client};
use bace_replication::SequenceKind;
use bace_types::EntityId;
use bace_wire::{
    GameActionEnvelope, GameEventEnvelope, PositionUpdate, Reader, WirePosition, Writer,
    opcode::{GameActionType, GameEventType, GameMessageOpcode},
};
use std::collections::BTreeMap;

const GOLEM_NAME: &str = "Sparring Golem";
const STARTER_WAND: u32 = 12748;
const WAND_SLOT: u32 = 0x0100_0000;

pub(super) struct ActionPeer<'a> {
    pub runtime: &'a mut GameRuntime,
    pub client: &'a mut Client,
    pub key: SessionKey,
    pub actor: EntityId,
}

impl ActionPeer<'_> {
    pub(super) fn send_action(&mut self, sequence: u32, action: GameActionType, payload: &[u8]) {
        let message = GameActionEnvelope {
            sequence,
            action,
            payload,
        }
        .encode(1024)
        .expect("mixed workload action fits the stock envelope");
        self.client
            .send_message_on_queue(self.runtime, self.key, 3, &message);
    }

    pub(super) fn send_movement(
        &mut self,
        sequence: u32,
        pose: WirePosition,
        style: u32,
        forward: bool,
    ) {
        let replica = self
            .runtime
            .players
            .replication(self.actor)
            .expect("entered workload player has replication epochs");
        let mut payload = Writer::new();
        payload.u32(0x6); // RawMotionState has style and forward command.
        payload.u32(style);
        // Pinned ACE MotionCommand.WalkForward and WalkBackwards.
        payload.u32(if forward { 0x4500_0005 } else { 0x4500_0006 });
        pose.write(&mut payload);
        for kind in [
            SequenceKind::ObjectInstance,
            SequenceKind::ObjectServerControl,
            SequenceKind::ObjectTeleport,
            SequenceKind::ObjectForcePosition,
        ] {
            payload.u16(replica.properties.current(kind, 0));
        }
        payload.bytes(&[1, 0, 0, 0]); // Ground contact plus alignment.
        self.send_action(sequence, GameActionType::MoveToState, &payload.into_bytes());
    }

    pub(super) fn move_item(&mut self, sequence: u32, item: ItemExercise, alternate: bool) {
        let (container, equipped) = item.location(self.actor, alternate);
        let mut payload = Writer::new();
        payload.u32(item.item);
        let action = if equipped != 0 {
            payload.u32(equipped);
            GameActionType::GetAndWieldItem
        } else {
            payload.u32(container);
            payload.u32(0);
            GameActionType::PutItemInContainer
        };
        self.send_action(sequence, action, &payload.into_bytes());
    }

    pub(super) fn send_stance(&mut self, sequence: u32, melee: bool) {
        let mode = if melee { 2_u32 } else { 1_u32 };
        self.send_action(
            sequence,
            GameActionType::ChangeCombatMode,
            &mode.to_le_bytes(),
        );
    }

    pub(super) fn send_melee(&mut self, sequence: u32, target: EntityId) {
        let mut payload = Writer::new();
        payload.u32(target.0);
        payload.u32(2); // Medium height.
        payload.u32(0.5_f32.to_bits());
        self.send_action(
            sequence,
            GameActionType::TargetedMeleeAttack,
            &payload.into_bytes(),
        );
    }
}

fn received_position(bytes: &[u8], actor: EntityId) -> Option<WirePosition> {
    let update = PositionUpdate::decode(bytes).ok()?;
    (update.object_id == actor.0).then_some(update.pack.position)
}

fn object_create_pose(
    runtime: &GameRuntime,
    actor: EntityId,
    bytes: &[u8],
) -> Option<WirePosition> {
    let model = runtime
        .visibility
        .service
        .registered_object_description(actor)?
        .model
        .encode(255)
        .ok()?;
    let mut reader = Reader::new(bytes.get(8..)?.strip_prefix(model.as_slice())?);
    let flags = reader.u32().ok()?;
    reader.u32().ok()?; // Physics state.
    if flags & 0x10000 != 0 {
        let motion_bytes = usize::try_from(reader.u32().ok()?).ok()?;
        reader.take(motion_bytes).ok()?;
        reader.u32().ok()?; // Autonomous flag.
    } else if flags & 0x20000 != 0 {
        reader.u32().ok()?; // Animation frame.
    }
    if flags & 0x8000 == 0 {
        return None;
    }
    WirePosition::decode(&mut reader).ok()
}

pub(super) fn accepted_pose(
    runtime: &GameRuntime,
    client: &Client,
    actor: EntityId,
    start: usize,
) -> Option<WirePosition> {
    observed_pose(client, actor, start).or_else(|| {
        // ObjectCreate has an encode-only wire projection. Its admitted
        // source provides the entry pose before the first position update.
        runtime
            .visibility
            .service
            .registered_object_description(actor)?
            .physics
            .options
            .position
    })
}

pub(super) fn observed_pose(
    client: &Client,
    actor: EntityId,
    start: usize,
) -> Option<WirePosition> {
    client
        .messages
        .iter()
        .skip(start)
        .rev()
        .find_map(|message| received_position(&message.bytes, actor))
}

fn horizontal_distance_squared(from: WirePosition, to: WirePosition) -> f32 {
    (from.origin[0] - to.origin[0]).powi(2) + (from.origin[1] - to.origin[1]).powi(2)
}

pub(super) fn movement_displaced(
    client: &Client,
    actor: EntityId,
    start: usize,
    from: WirePosition,
) -> bool {
    const MIN_DISPLACEMENT_SQUARED: f32 = 0.12 * 0.12;
    client.messages.iter().skip(start).any(|message| {
        received_position(&message.bytes, actor).is_some_and(|pose| {
            pose.cell >> 16 == from.cell >> 16
                && horizontal_distance_squared(from, pose) > MIN_DISPLACEMENT_SQUARED
        })
    })
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ItemExercise {
    pub item: u32,
    pack: Option<u32>,
}

impl ItemExercise {
    pub(super) fn location(self, actor: EntityId, alternate: bool) -> (u32, u32) {
        match (alternate, self.pack) {
            (false, _) => (actor.0, 0),
            (true, Some(pack)) => (pack, 0),
            (true, None) => (actor.0, WAND_SLOT),
        }
    }
}

pub(super) fn starter_item(
    runtime: &GameRuntime,
    key: SessionKey,
    move_to_pack: bool,
) -> Option<ItemExercise> {
    let loaded = &runtime.sessions.get(&key)?.loading.as_ref()?.loaded;
    let item = loaded
        .inventory
        .iter()
        .find(|item| item.entity.state.weenie_id == STARTER_WAND)?;
    let pack = if move_to_pack {
        Some(
            loaded
                .inventory
                .iter()
                .find(|item| {
                    matches!(
                        item.placement,
                        bace_storage_codec::ItemPlacementV2::Contained {
                            pack_slot: true,
                            ..
                        }
                    )
                })?
                .entity
                .object_id,
        )
    } else {
        None
    };
    Some(ItemExercise {
        item: item.entity.object_id,
        pack,
    })
}

pub(super) enum ItemResult {
    Moved,
    Rejected,
}

pub(super) fn item_move_result(
    client: &Client,
    actor: EntityId,
    item: ItemExercise,
    alternate: bool,
    start: usize,
) -> Option<ItemResult> {
    let (container, equipped) = item.location(actor, alternate);
    let (expected, destination) = if equipped != 0 {
        (GameEventType::WieldObject, equipped)
    } else {
        (GameEventType::InventoryPutObjInContainer, container)
    };
    client.messages.iter().skip(start).find_map(|message| {
        let event = GameEventEnvelope::decode(&message.bytes, 4096).ok()?;
        let mut payload = Reader::new(event.payload);
        if event.object_id != actor.0 || payload.u32() != Ok(item.item) {
            return None;
        }
        if event.event == GameEventType::InventoryServerSaveFailed {
            return Some(ItemResult::Rejected);
        }
        (event.event == expected && payload.u32() == Ok(destination)).then_some(ItemResult::Moved)
    })
}

pub(super) fn golem_targets(
    runtime: &GameRuntime,
    client: &Client,
    start: usize,
    from: WirePosition,
    assigned: Option<super::layout::Encounter>,
) -> Vec<EntityId> {
    let mut known = BTreeMap::new();
    for message in client
        .messages
        .iter()
        .skip(start)
        .filter(|msg| msg.queue == 10)
    {
        let mut wire = Reader::new(&message.bytes);
        let (Ok(opcode), Ok(id)) = (wire.u32(), wire.u32()) else {
            continue;
        };
        let entity = EntityId(id);
        if opcode == GameMessageOpcode::ObjectDelete.0 {
            known.remove(&entity);
        } else if opcode == GameMessageOpcode::ObjectCreate.0
            && runtime.visibility.service.registered_object_name(entity) == Some(GOLEM_NAME)
            && let Some(pose) = object_create_pose(runtime, entity, &message.bytes)
            && pose.cell >> 16 == from.cell >> 16
            && assigned.is_none_or(|encounter| {
                let x = pose.origin[0] - encounter.origin[0];
                let y = pose.origin[1] - encounter.origin[1];
                pose.cell == encounter.cell && x * x + y * y <= 2.5 * 2.5
            })
        {
            known.insert(entity, horizontal_distance_squared(from, pose));
        }
    }
    let mut ordered = known.into_iter().collect::<Vec<_>>();
    ordered.sort_by(|(_, left), (_, right)| left.total_cmp(right));
    ordered.into_iter().map(|(entity, _)| entity).collect()
}

#[derive(Debug, Default)]
pub(super) struct CombatResult {
    pub hits: usize,
    pub evasions: usize,
    pub retaliations: usize,
}

pub(super) fn combat_result(client: &Client, actor: EntityId, start: usize) -> CombatResult {
    let mut result = CombatResult::default();
    for message in client.messages.iter().skip(start) {
        let Ok(event) = GameEventEnvelope::decode(&message.bytes, 4096) else {
            continue;
        };
        if event.object_id != actor.0 {
            continue;
        }
        let count = match event.event {
            GameEventType::AttackerNotification => &mut result.hits,
            GameEventType::EvasionAttackerNotification => &mut result.evasions,
            GameEventType::DefenderNotification | GameEventType::EvasionDefenderNotification => {
                &mut result.retaliations
            }
            _ => continue,
        };
        if Reader::new(event.payload).string16(96).as_deref() == Ok(GOLEM_NAME) {
            *count += 1;
        }
    }
    result
}

//! Receipt-gated item acceptance precedes the authored Give invocation.
use super::*;

/// Distinguish the outcomes in ACE Player_Inventory.cs:3190–3257,3380–3477.
/// Internal conflicts retain their existing failure and never select a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcHandInRejection {
    MissingItem,
    InvalidAmount,
    Trading,
    ActivePet,
    Cowers,
    Busy,
    Cancelled,
    NotWanted,
    GiveDisabled,
    Failure(NpcFailure),
}
impl From<NpcFailure> for NpcHandInRejection {
    fn from(error: NpcFailure) -> Self {
        Self::Failure(error)
    }
}
impl NpcHandInRejection {
    pub(crate) fn failure(self) -> NpcFailure {
        match self {
            Self::NotWanted => NpcFailure::MissingContent,
            Self::Busy => NpcFailure::DurabilityPending,
            Self::Failure(error) => error,
            _ => NpcFailure::InvalidInput,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcHandInRequest {
    pub context: bace_gameplay_api::ActionContext,
    pub source: EntityId,
    pub item: EntityId,
    /// Server-owned item mutation revision and PropertyInt.Attuned (114).
    /// Missing durable evidence must never default to an ordinary item.
    pub item_attunement: Option<(u64, i32)>,
    /// Server-held descendants in ID order. Each tuple carries the exact item
    /// revision and PropertyInt.Attuned. An empty slice proves an empty bag
    /// only if the simulation also finds no descendants.
    pub contents: std::sync::Arc<[(EntityId, u64, i32)]>,
    pub count: u32,
    pub event: [u8; 16],
    pub operation: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct NpcHandInTicket {
    /// Exact source category selected before acceptance: Refuse1 or Give6.
    pub category: u32,
    pub character_revision: u64,
    pub accepted_count: u32,
    pub request: NpcHandInRequest,
    pub inventory: crate::InventoryTicket,
    pub checkpoint: NpcSourceCheckpoint,
}
impl Npcs {
    fn handin_source(
        &self,
        actor: EntityId,
        recipient: EntityId,
        world: &World,
    ) -> Result<&Source, NpcHandInRejection> {
        let source = self
            .sources
            .get(&recipient)
            .ok_or(NpcFailure::MissingActor)?;
        if source.manager.busy() {
            return Err(NpcHandInRejection::Busy);
        }
        if !source.recovery_ready
            || source.journal_hold.is_some()
            || source.manager.has_detached()
            || self.reserved(recipient)
        {
            return Err(NpcFailure::DurabilityPending.into());
        }
        if !super::signals::within_use_radius(world, actor, recipient, source.use_radius)? {
            return Err(NpcHandInRejection::Cancelled);
        }
        Ok(source)
    }

    /// ACE Player_Inventory.cs:3460. An automatic deed return needs both
    /// flags, in addition to the normal live source and distance checks.
    pub(crate) fn accepts_deed(&self, actor: EntityId, recipient: EntityId, world: &World) -> bool {
        let Ok(source) = self.handin_source(actor, recipient, world) else {
            return false;
        };
        // Recheck the live script after cold housing preparation. A new
        // explicit Refuse or Give must never fall through to abandonment.
        let unscripted = [1, 6].into_iter().all(|category| {
            matches!(
                source.manager.program().select(
                    &NativeTrigger {
                        category,
                        template: Some(9549),
                        random: false,
                        ..Default::default()
                    },
                    None
                ),
                Ok(None)
            )
        });
        unscripted
            && world.combatant(actor).is_some_and(|c| c.health() > 0)
            && !world.is_in_portal_transit(actor)
            && world.combatant(recipient).is_none_or(|c| c.health() > 0)
            && world.properties(recipient).is_some_and(|properties| {
                [8, 79].into_iter().all(|id| {
                    matches!(
                        properties.get(bace_entity::PropertyFamily::Bool, id),
                        Some(bace_entity::PropertyValue::Bool(true))
                    )
                })
            })
    }

    pub(crate) fn preview_handin(
        &self,
        request: &NpcHandInRequest,
        template: u32,
        accept_all: bool,
        world: &World,
        tick: u64,
    ) -> Result<(NpcSourceCheckpoint, u32), NpcHandInRejection> {
        if request.count == 0 || request.event == [0; 16] || request.operation == 0 {
            return Err(NpcFailure::InvalidInput.into());
        }
        let source = self.handin_source(request.context.actor, request.source, world)?;
        let root = self.root.as_ref().ok_or(NpcFailure::MissingContent)?;
        let mut random = root
            .event_stream(request.event, Domain::Npc)
            .map_err(|_| NpcFailure::InvalidInput)?;
        let draw = (random.next_u64().map_err(|_| NpcFailure::Capacity)? >> 11) as f64
            * (1.0 / 9_007_199_254_740_992.0);
        let logical_now = tick as f64 / 30.0 + source.clock_offset;
        // Pinned WorldObject.HasGiveOrRefuseEmoteForItem: Refuse precedes Give,
        // including an empty selected Refuse set. Each lookup consumes its draw.
        let context = NpcContext {
            source: request.source,
            target: Some(request.context.actor),
            operation: request.operation,
        };
        let refusal = source
            .manager
            .preview_selected_trigger(
                &NativeTrigger {
                    category: 1,
                    template: Some(template),
                    ..Default::default()
                },
                context,
                logical_now,
                Some(draw),
            )
            .map_err(|_| NpcFailure::Conflict)?;
        let (vm, category) = if let Some(refusal) = refusal {
            (refusal, 1)
        } else {
            let draw = (random.next_u64().map_err(|_| NpcFailure::Capacity)? >> 11) as f64
                * (1.0 / 9_007_199_254_740_992.0);
            let given = source
                .manager
                .preview_selected_trigger(
                    &NativeTrigger {
                        category: 6,
                        template: Some(template),
                        ..Default::default()
                    },
                    context,
                    logical_now,
                    Some(draw),
                )
                .map_err(|_| NpcFailure::Conflict)?;
            if let Some(given) = given {
                (given, 6)
            } else if accept_all {
                (source.manager.checkpoint(), 6)
            } else {
                return Err(NpcHandInRejection::NotWanted);
            }
        };
        let invocation = NpcInvocationCheckpoint {
            operation: request.operation,
            event_id: request.event,
            key_version: root.key_version(),
            random_position: random.position(),
        };
        Ok((
            NpcSourceCheckpoint {
                inventory: None,
                location: Some({
                    let (cell, state) = world
                        .actor_state(request.source)
                        .map_err(|_| NpcFailure::MissingActor)?;
                    NpcSourceLocation {
                        cell,
                        position: state.position(),
                        heading: state.heading_radians(),
                        facts: bace_emotes::NpcActorFacts {
                            player: world
                                .combatant(request.source)
                                .is_some_and(|c| c.profile().player),
                            creature: world.combatant(request.source).is_some(),
                        },
                    }
                }),
                properties: world.properties(request.source).cloned(),
                source_quests: self.quests.get(&request.source).map(|q| {
                    (
                        q.revision(),
                        q.iter().map(|(n, p)| (n.to_owned(), p)).collect(),
                    )
                }),
                archive: None,
                source: request.source,
                active_operation: request.operation,
                invocations: vec![invocation],
                logical_now,
                event_id: request.event,
                key_version: root.key_version(),
                random_position: random.position(),
                vm,
                pending: vec![],
            },
            category,
        ))
    }
}

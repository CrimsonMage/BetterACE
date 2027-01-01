//! GDLE 353cbab5 MonsterAI.cpp FindTarget and PhatSDK/GameEnums.h use
//! exact tactic values. ACE 47edade3 Creature_Combat.SameFaction tests
//! the intersection of Faction1Bits. Never take damage history as proof
//! that a target is still present, attackable or within reach.
use super::*;
use bace_entity::{PropertyFamily as F, PropertyValue as V};

#[derive(Clone, Copy)]
pub(super) struct Tactics {
    pub(super) choice: i32,
    faction: i32,
}

impl Tactics {
    pub(super) const NEAREST: Self = Self {
        choice: 0x40,
        faction: 0,
    };
    pub(super) fn from_source(source: &bace_content::WeenieV1) -> Self {
        let int = |key| {
            source
                .properties
                .ints
                .iter()
                .find(|v| v.id == key)
                .map_or(0, |v| v.value)
        };
        Self {
            choice: int(68),
            faction: int(281),
        }
    }
}

fn int(world: &World, id: EntityId, key: u32) -> Option<i32> {
    match world.properties(id)?.get(F::Int, key)? {
        V::Int(v) => Some(*v),
        _ => None,
    }
}

pub(super) fn select(
    world: &World,
    actor: EntityId,
    npc: &Npc,
    awareness: Awareness,
    profiles: &impl Fn(EntityId) -> (bool, Option<u32>),
    candidates: &[(EntityId, Option<CellId>)],
    mut draw: impl FnMut(u64) -> Result<u64, PveError>,
) -> Result<Option<(EntityId, Vec3)>, PveError> {
    let (cell, state) = world
        .actor_state(actor)
        .map_err(|_| PveError::MissingActor)?;
    let tactics = int(world, actor, 68).unwrap_or(npc.tactics.choice);
    let faction = int(world, actor, 281).unwrap_or(npc.tactics.faction);
    let contributors = world
        .combatant(actor)
        .ok_or(PveError::MissingActor)?
        .contributors();
    let mut best = None;
    let mut score = f64::NEG_INFINITY;
    let mut ties = 0;
    // Look up the current target before scanning the cell population or drawing.
    let current = npc.target.and_then(|id| {
        world
            .actor_state(id)
            .ok()
            .map(|(cell, state)| (id, cell, state))
    });
    let others = candidates.iter().filter_map(|&(id, stable_cell)| {
        if Some(id) == npc.target
            || stable_cell.is_some_and(|target_cell| {
                cell != target_cell
                    && !world
                        .cells_share_visibility(cell, target_cell)
                        .unwrap_or(false)
            })
        {
            return None;
        }
        let (target_cell, state) = world.actor_state(id).ok()?;
        Some((id, target_cell, state))
    });
    for (id, target_cell, target_state) in current.into_iter().chain(others) {
        if id == actor {
            continue;
        }
        let Some(candidate) = world.combatant(id) else {
            continue;
        };
        if candidate.health() == 0
            || world.is_in_portal_transit(id)
            || world.actor_region_dormant(id)
        {
            continue;
        }
        let (pet, level) = profiles(id);
        if !(candidate.profile().player || pet) {
            continue;
        }
        let position = if cell == target_cell {
            target_state.position()
        } else {
            if !world
                .cells_share_visibility(cell, target_cell)
                .unwrap_or(false)
            {
                continue;
            }
            let Ok((projected, _)) = world.actor_in_frame(id, cell) else {
                continue;
            };
            projected
        };
        let distance = (position - state.position()).length_squared();
        if distance >= npc.leash.chase_range * npc.leash.chase_range {
            continue;
        }
        let current = npc.target == Some(id);
        let facts = TargetCandidate {
            actor: id.0,
            distance_squared: distance,
            attackable: !matches!(
                world.properties(id).and_then(|p| p.get(F::Bool, 19)),
                Some(V::Bool(false))
            ),
            has_targeting_tactic: int(world, id, 68).is_some_and(|v| v != 0),
            teleporting: false,
            same_faction: faction != 0 && int(world, id, 281).is_some_and(|v| v & faction != 0),
            retaliate: current
                && npc
                    .provoked_until
                    .is_some_and(|until| npc.thought_at < until),
            player_or_combat_pet: true,
        };
        if !awareness.eligible(&facts).unwrap_or(false) {
            continue;
        }
        if current {
            return Ok(Some((id, position)));
        }
        let level =
            || f64::from(level.unwrap_or_else(|| int(world, id, 25).unwrap_or(1).max(1) as u32));
        let rating = match tactics {
            0x10 => -level(),
            0x20 => level(),
            0x40 => -f64::from(distance),
            _ => f64::from(
                contributors
                    .iter()
                    .find(|(who, _)| *who == id)
                    .map_or(0., |(_, n)| *n),
            ),
        };
        if rating > score {
            score = rating;
            best = Some((id, position));
            ties = 1;
        } else if rating == score && rating == 0. && !matches!(tactics, 0x10 | 0x20 | 0x40) {
            // Reservoir selection samples only eligible actors, with no per-scan Vec.
            ties += 1;
            if draw(ties)? == 0 {
                best = Some((id, position));
            }
        }
    }
    Ok(best)
}

//! Synthetic encounter plan shared by the comparator and its private seed helper.
use bace_content::Position;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs::File, io::Read, path::Path};

#[cfg(test)]
mod tests;

const MAX_BYTES: u64 = 256 * 1024;

pub(super) fn combat_roles(players: usize, grouped: bool) -> usize {
    if players <= 100 {
        players.div_ceil(4).min(12)
    } else {
        let n = (players * 3).div_ceil(25);
        // Version 2 needs a full four-person party at each anchor.
        if grouped { n.next_multiple_of(4) } else { n }
    }
}

pub(super) fn assigned_roles(players: usize, plan: Option<&EncounterPlan>) -> usize {
    plan.map_or_else(|| combat_roles(players, false), |p| p.seats.len())
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EncounterPlan {
    pub(super) version: u32,
    pub(super) players: usize,
    pub(super) seats: Vec<CombatSeat>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CombatSeat {
    pub(super) index: usize,
    pub(super) position: Position,
    pub(super) anchor: EncounterAnchor,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EncounterAnchor {
    pub(super) authored: u32,
    pub(super) cell: u32,
    pub(super) origin: [f32; 3],
}

impl EncounterPlan {
    pub(super) fn read(path: &Path, players: usize, minute: bool) -> Result<Self, String> {
        let mut input = String::new();
        File::open(path)
            .and_then(|file| file.take(MAX_BYTES + 1).read_to_string(&mut input))
            .map_err(|error| error.to_string())?;
        if input.len() as u64 > MAX_BYTES {
            return Err("synthetic encounter plan byte limit".into());
        }
        let plan: Self = toml::from_str(&input).map_err(|error| error.to_string())?;
        if plan.version == 2 && !minute {
            return Err("group encounter seats require the mixed minute".into());
        }
        plan.validate(players)?;
        Ok(plan)
    }

    pub(super) fn validate(&self, players: usize) -> Result<(), String> {
        let group = match self.version {
            1 => 1,
            2 => 4,
            _ => return Err("unsupported synthetic encounter plan".into()),
        };
        if !self.seats.len().is_multiple_of(group)
            || self.players != players
            || !(101..=1_000).contains(&players)
            || self.seats.len() != combat_roles(players, group == 4)
        {
            return Err("synthetic encounter plan cohort mismatch".into());
        }
        let mut targets = BTreeSet::new();
        for (ordinal, seat) in self.seats.iter().enumerate() {
            let position = &seat.position;
            let anchor = seat.anchor;
            // The standalone comparison retains distinct targets. In a v2
            // minute four adjacent seats attack the same authored creature
            // from different positions. Never guess or alias an anchor ID.
            let start = ordinal - ordinal % group;
            let shared = self.seats[start].anchor;
            if start == ordinal {
                if !targets.insert(anchor.authored) {
                    return Err("duplicate encounter target".into());
                }
            } else if anchor.authored != shared.authored
                || anchor.cell != shared.cell
                || anchor.origin != shared.origin
                || self.seats[start..ordinal].iter().any(|other| {
                    let dx = other.position.position_x - position.position_x;
                    let dy = other.position.position_y - position.position_y;
                    dx * dx + dy * dy < 0.25
                })
            {
                return Err("mismatched or overlapping group seat".into());
            }
            let offset = [
                position.position_x - anchor.origin[0],
                position.position_y - anchor.origin[1],
                position.position_z - anchor.origin[2],
            ];
            let rotation = [
                position.rotation_w,
                position.rotation_x,
                position.rotation_y,
                position.rotation_z,
            ];
            if seat.index != ordinal * 4
                || seat.index >= players
                || anchor.authored == 0
                || anchor.cell == 0
                || position.obj_cell_id != anchor.cell
                || !(0.25..=4.0).contains(&offset.iter().map(|value| value * value).sum::<f32>())
                || !(0.999..=1.001)
                    .contains(&rotation.iter().map(|value| value * value).sum::<f32>())
            {
                return Err(format!(
                    "invalid synthetic encounter seat at index {}",
                    seat.index
                ));
            }
        }
        Ok(())
    }

    pub(super) fn seat(&self, index: usize) -> Option<&CombatSeat> {
        self.seats.get(index / 4).filter(|seat| seat.index == index)
    }
}

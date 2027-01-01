//! Exact XP, family and innate before-state checks are part of the same
//! placement operation that consumes one augmentation device.
use super::*;
use crate::game_inventory::set;
use bace_character::{AugmentationChange, AugmentationRule};
use bace_gameplay_api::{ProgressionTarget, TraitDetails};
pub(super) fn patch(
    saved: &PlayerSaveV6,
    change: AugmentationChange,
    revision: u64,
) -> Result<PlayerSaveV6, SkillSaveError> {
    let invalid = || SkillSaveError::Progression(ProgressionSaveError::StaleState);
    saved.validate()?;
    let rule = AugmentationRule::for_kind(change.kind).ok_or_else(invalid)?;
    let mut next = saved.clone();
    let p = &mut next.player.entity.state.properties;
    let xp = p.int64s.iter().find(|p| p.id == 2).map_or(0, |p| p.value);
    if saved.player.entity.mutation_revision != revision
        || revision.checked_add(1) != Some(change.revision)
        || change.available_experience.checked_add(change.cost)
            != Some(u64::try_from(xp).map_err(|_| invalid())?)
        || !(1..=rule.limit).contains(&change.rank)
        || rule.extra.is_some() != change.extra.is_some()
        || rule.attribute.is_some() != change.attribute.is_some()
        || (change.kind == 13) != change.capacity.is_some()
    {
        return Err(invalid());
    }
    for (stat, value) in
        std::iter::once((rule.stat, change.rank)).chain(rule.extra.zip(change.extra))
    {
        if p.ints
            .iter()
            .find(|p| p.id == stat)
            .map_or(0, |p| p.value)
            .checked_add(1)
            != Some(value)
            || !(1..=if stat == 7 { 1024 } else { rule.limit }).contains(&value)
        {
            return Err(invalid());
        }
        set(&mut p.ints, stat, value);
    }
    if let Some(attribute) = change.attribute {
        let (ProgressionTarget::Attribute(id), Some(TraitDetails::Attribute { starting_value })) =
            (attribute.target, attribute.details)
        else {
            return Err(invalid());
        };
        let row = &mut p
            .attributes
            .iter_mut()
            .find(|a| a.id == id as u32)
            .ok_or_else(invalid)?
            .value;
        if Some(id) != rule.attribute
            || row.init_level >= 96
            || row.init_level + 5 != starting_value
            || row.level_from_cp != u32::from(attribute.ranks)
            || row.cp_spent != attribute.experience_spent
        {
            return Err(invalid());
        }
        row.init_level = starting_value;
    }
    set(&mut p.int64s, 2, change.available_experience as i64);
    next.player.entity.mutation_revision = change.revision;
    next.validate()?;
    Ok(next)
}

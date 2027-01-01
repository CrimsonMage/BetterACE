//! Recheck persistent ammunition requirements before reserving a projectile.
//! A restored stack can predate a skill change. Temporary buffs and the
//! login-time wield flag cannot satisfy a base skill or training requirement.
use super::{CombatRejection, CombatSkills};
use bace_inventory::WieldCriterion;

pub(super) fn check_skills(
    item: &bace_content::WeenieV1,
    skills: Option<&CombatSkills>,
) -> Result<(), CombatRejection> {
    for requirement in
        WieldCriterion::from_ints(item.properties.ints.iter().map(|p| (p.id, p.value)))
    {
        // Fletching and Missile Weapons have stable modern IDs. Retired weapon
        // skill conversion remains with the full equipment admission policy.
        if matches!(requirement.kind, 2 | 8) && matches!(requirement.key, 37 | 47) {
            let skill = skills.and_then(|s| s.values.get(&(requirement.key as u32)));
            requirement
                .check_skill(skill.map(|s| (s.base, s.current, s.advancement as u32)))
                .map_err(|_| CombatRejection::InvalidRequest)?;
        }
    }
    Ok(())
}

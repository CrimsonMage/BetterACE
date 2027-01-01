//! Live PK and attack eligibility from the current combat profiles.
use super::*;
impl Combat {
    pub(crate) fn spell_permission(
        &self,
        source: EntityId,
        target: EntityId,
        helpful: bool,
        world: &World,
    ) -> Result<(), bace_gameplay_api::CastRejection> {
        use bace_gameplay_api::CastRejection as E;
        let source_state = world.combatant(source).ok_or(E::MissingActor)?;
        let target_state = world.combatant(target).ok_or(E::MissingActor)?;
        if source == target {
            return Ok(());
        }
        if !helpful && target_state.lifestone_protected() {
            return Err(E::InvalidTarget);
        }
        match (self.physical.get(&source), self.physical.get(&target)) {
            (Some(a), Some(b)) => {
                if !helpful && (!b.attackable || b.immune || b.lifestone_protected) {
                    return Err(E::InvalidTarget);
                }
                if a.player && b.player {
                    let allowed = if helpful {
                        bace_combat::physical::pk_action_allowed(
                            true,
                            live_pk(world, source, a.pk),
                            live_pk(world, target, b.pk),
                        )
                    } else {
                        runtime_permission(world, source, target, a, b)
                    };
                    if !allowed {
                        return Err(E::InvalidTarget);
                    }
                }
                Ok(())
            }
            _ if source_state.profile().player && target_state.profile().player => {
                Err(E::InvalidTarget)
            }
            _ => Ok(()),
        }
    }
}

pub(in crate::combat) fn live_pk(world: &World, actor: EntityId, fallback: PkStatus) -> PkStatus {
    if let Some(value) = world.combatant(actor).and_then(|c| c.death_pk_status()) {
        return match value {
            2 => PkStatus::Npk,
            4 => PkStatus::Pk,
            64 => PkStatus::PkLite,
            32 => PkStatus::Free,
            16 => PkStatus::RubberGlue,
            _ => PkStatus::Protected,
        };
    }

    match world
        .properties(actor)
        .and_then(|p| p.get(bace_entity::PropertyFamily::Int, 134))
    {
        Some(bace_entity::PropertyValue::Int(v)) => match v {
            2 => PkStatus::Npk,
            4 => PkStatus::Pk,
            64 => PkStatus::PkLite,
            32 => PkStatus::Free,
            16 => PkStatus::RubberGlue,
            _ => PkStatus::Protected,
        },
        _ => fallback,
    }
}
pub(in crate::combat) fn runtime_permission(
    world: &World,
    a: EntityId,
    b: EntityId,
    source: &PhysicalCombatProfile,
    target: &PhysicalCombatProfile,
) -> bool {
    bace_combat::physical::physical_permission_with_status(
        source,
        target,
        live_pk(world, a, source.pk),
        live_pk(world, b, target.pk),
    )
}

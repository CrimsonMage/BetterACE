//! BetterACE ring coverage uses the same authored flying bodies and outcome
//! pipeline. A cast owns at most one accepted contact per target incarnation.
use super::*;
use bace_types::ObjectGuid;

#[derive(Clone, Copy, Debug)]
pub(super) struct RingRay {
    pub group: ObjectGuid,
    pub sector: bace_world::RadialSweep,
}
pub(super) struct RingCast {
    remaining: u16,
    contacts: BTreeSet<(EntityId, u64)>,
}
impl RingCast {
    pub(super) fn new(remaining: u16) -> Self {
        Self {
            remaining,
            contacts: BTreeSet::new(),
        }
    }
    pub(super) fn step(
        &mut self,
        world: &mut World,
        id: EntityId,
        ray: &mut RingRay,
    ) -> Result<ProjectileStep, bace_world::WorldError> {
        let result =
            world.step_radial_projectile_filtered(id, 1. / 30., ray.sector, |world, target| {
                world
                    .combatant(target)
                    .is_some_and(|state| !self.contacts.contains(&(target, state.incarnation())))
            })?;
        ray.sector.first = false;
        if let ProjectileStep::Impact {
            target: Some(target),
        } = result
            && let Some(state) = world.combatant(EntityId(target))
        {
            self.contacts
                .insert((EntityId(target), state.incarnation()));
        }
        Ok(result)
    }
}
impl Magic {
    pub(super) fn retire_ring_ray(&mut self, ring: Option<RingRay>) {
        if let Some(ray) = ring
            && let Some(cast) = self.rings.get_mut(&ray.group)
        {
            cast.remaining -= 1;
            if cast.remaining == 0 {
                self.rings.remove(&ray.group);
            }
        }
    }
}

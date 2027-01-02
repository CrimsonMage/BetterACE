use super::Kernel;
use bace_world::WorldError;

impl Kernel {
    pub(super) fn step_physics_with_fall_damage(&mut self) -> Result<(), WorldError> {
        self.advance_idle_stops();
        let characters = &self.characters;
        let pending = &mut self.pending_fall_damage;
        let portals = &mut self.portals;
        portals.sweep.clear();
        let housing = &self.housing;
        let staff = &self.staff;
        let allegiances = &self.allegiances.registry;
        self.world.tick_with_entry_permissions(
            |actor, landing| {
                if !characters.entered(actor) {
                    return;
                }
                let amount = bace_combat::fall_damage(landing.drop_meters());
                if amount > 0 {
                    let unapplied = pending.entry(actor).or_default();
                    *unapplied = unapplied.saturating_add(amount);
                }
            },
            |actor, before, after| {
                if characters.entered(actor) {
                    portals.collect_portal_motion(actor, before, after);
                }
            },
            |actor, restriction| {
                characters.entered_binding(actor).is_some_and(|binding| {
                    // ACE WeenieObject.CanBypassMoveRestrictions. This only
                    // satisfies cell restrictions, never the geometry sweep.
                    staff.ignores_house_barriers(binding)
                        || housing.permits_entry(
                            restriction,
                            binding,
                            allegiances.node(actor).map(|n| n.monarch),
                        )
                })
            },
        )?;

        // At most one record per admitted player. Retain damage until both the
        // health owner and the existing combat outbox can accept the mutation.
        pending.retain(|&actor, amount| {
            self.world
                .combatant(actor)
                .is_some_and(|state| state.health() > 0)
                && !self
                    .combat
                    .apply_fall_damage(&mut self.world, actor, *amount)
        });
        self.process_portal_traversal();
        Ok(())
    }
}

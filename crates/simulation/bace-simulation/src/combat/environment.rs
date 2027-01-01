use super::{Combat, CombatEvent, DeathBlow};
use bace_types::EntityId;
use bace_world::World;

impl Combat {
    pub(crate) fn apply_fall_damage(
        &mut self,
        world: &mut World,
        actor: EntityId,
        amount: u32,
    ) -> bool {
        if self.events.len() >= self.capacity {
            return false;
        }
        let Ok(amount) = world.damage_unattributed(actor, amount) else {
            return false;
        };
        if amount != 0 {
            self.publish_environmental_damage(world, actor, amount, 0);
        }
        true
    }

    pub(crate) fn can_publish_environmental_damage(&self) -> bool {
        self.events.len() < self.capacity
    }

    // The caller already applied the health delta and preflighted outbox
    // capacity on this same owner. Never charge the vital a second time.
    pub(crate) fn publish_environmental_damage(
        &mut self,
        world: &World,
        actor: EntityId,
        amount: u32,
        damage_type: u32,
    ) {
        debug_assert!(self.can_publish_environmental_damage());
        let state = world.combatant(actor).expect("damage target is present");
        let killed = state.health() == 0;
        self.events.push_back(CombatEvent::Damage {
            target_incarnation: state.incarnation(),
            attacker: None,
            death_blow: killed.then_some(DeathBlow {
                damage_type,
                critical: false,
            }),
            target: actor,
            amount,
            current: state.health(),
            maximum: state.profile().maximum_health,
            killed,
            revision: state.revision(),
        });
    }

    pub(crate) fn has_queued_lethal_damage_for(&self, actor: EntityId) -> bool {
        self.events.iter().any(|event| {
            matches!(event, CombatEvent::Damage { target, killed: true, .. } if *target == actor)
        })
    }
}

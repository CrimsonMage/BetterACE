//! ACE Food.BoostVital records health losses and calls OnDeath on lethal
//! drinks. Reuse the incarnation-checked death path for environmental damage.
use super::*;

fn health_loss(ticket: &HealingKitTicket) -> Option<u32> {
    ticket
        .vitals
        .iter()
        .find(|v| v.vital == EntityVital::Health && v.after < v.before)
        .map(|v| v.before - v.after)
}

impl Kernel {
    pub(in crate::kernel) fn food_receipt_blocked(&self, command: &C) -> bool {
        matches!(command, C::Commit { operation, .. }
            if self.healing_kits.pending.get(operation)
                .is_some_and(|ticket| self.food_damage_blocked(ticket)))
    }

    pub(super) fn food_damage_blocked(&self, ticket: &HealingKitTicket) -> bool {
        !self.combat.can_publish_environmental_damage() && health_loss(ticket).is_some()
    }

    pub(super) fn publish_food_damage(&mut self, ticket: &HealingKitTicket) {
        if let Some(amount) = health_loss(ticket) {
            self.combat
                .publish_environmental_damage(&self.world, ticket.target, amount, 0x80);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{food_fixture, food_use};
    use super::*;

    #[test]
    fn lethal_drink_emits_one_health_death_only_after_the_stack_receipt() {
        let mut k = food_fixture();
        let actor = EntityId(1);
        k.enqueue(food_use(Some(EntityVital::Health), -50, None))
            .unwrap();
        let mut ticket = None;
        for _ in 0..30 {
            k.step().unwrap();
            if let Some(outcome) = k.take_healing_kit_outcome()
                && let D::Proposed(proposal) = outcome.result.unwrap()
            {
                ticket = Some(proposal);
                break;
            }
        }
        let ticket = ticket.expect("drink motion");
        assert_eq!(
            k.world.vital(actor, EntityVital::Health).unwrap().current,
            40
        );
        assert!(!k.combat.has_queued_lethal_damage_for(actor));
        let commit = C::Commit {
            operation: ticket.operation,
            correlation: 10,
            receipt: Some(crate::InventoryReceipt {
                operation: ticket.operation,
                revisions: vec![(EntityId(10), 2)],
            }),
        };
        assert!(matches!(
            k.apply_healing_kit_command(commit.clone()).result,
            Ok(D::Committed(_))
        ));
        assert!(k.apply_healing_kit_command(commit).result.is_err());
        assert!(k.combat.has_queued_lethal_damage_for(actor));
        assert!(
            matches!(k.combat.take_event(),Some(crate::CombatEvent::Damage {
            target, killed:true, amount:40,current:0, death_blow:Some(crate::DeathBlow {damage_type:0x80,critical:false}), ..
        }) if target==actor)
        );
        assert!(!k.combat.has_queued_lethal_damage_for(actor));
    }
}

//! One authored player heartbeat. Fractional credit and unsent updates belong
//! to the admitted player incarnation and are retired with it.
use super::*;
use bace_character::PlayerRegeneration;
use bace_entity::{EntityVital, PropertyFamily, PropertyValue, VitalMutation};
use bace_gameplay_api::VitalId;

const POOLS: [(EntityVital, VitalId, u32); 3] = [
    (EntityVital::Health, VitalId::MaxHealth, 3),
    (EntityVital::Stamina, VitalId::MaxStamina, 4),
    (EntityVital::Mana, VitalId::MaxMana, 5),
];

pub(super) struct VitalRecovery {
    rates: [f64; 3],
    interval: u64,
    next: u64,
    partial: [f64; 3],
    /// Health and mana have independent combat/spell publishers. Only track
    /// outstanding regen there. Stamina also coalesces ordinary movement costs.
    reported: [Option<u32>; 3],
}

impl Kernel {
    pub(super) fn step_player_vitals(
        &mut self,
        actor: EntityId,
        tick: u64,
    ) -> Result<(), SimulationError> {
        if !self.characters.entered(actor) {
            return Ok(());
        }
        let Some(combatant) = self.world.combatant(actor) else {
            return Ok(());
        };
        let recovery = self.vital_recovery.entry(actor).or_insert_with(|| {
            let source = self.combat.physical_refresh_source(actor);
            let float = |id| {
                source
                    .and_then(|source| source.weenie.properties.floats.iter().find(|p| p.id == id))
                    .map(|property| property.value)
            };
            let rates = POOLS.map(|(_, _, id)| float(id).unwrap_or(0.0));
            let interval = (float(1).unwrap_or(5.0) * 30.0).ceil() as u64;
            let next = self.equipment_mana.players.get(&actor).map_or_else(
                || tick.saturating_sub(1).saturating_add(interval),
                |heartbeat| (heartbeat.next * 30.0).ceil() as u64,
            );
            let stamina = self
                .player_world_seen
                .get(&actor)
                .and_then(|snapshot| snapshot.vitals[1])
                .or_else(|| combatant.vital(EntityVital::Stamina))
                .map(|pool| pool.current);
            VitalRecovery {
                rates,
                interval,
                next,
                partial: [0.0; 3],
                reported: [None, stamina, None],
            }
        });
        if recovery.interval > 0
            && tick >= recovery.next
            && combatant.health() > 0
            && !self.characters.reserved(actor)
            && !self.world.is_in_portal_transit(actor)
            && !self.world.has_reserved_vitals(actor)
        {
            let physical = self.combat.physical_profile(actor);
            let player = PlayerRegeneration {
                base_strength: physical.map_or(0, |profile| profile.base_strength),
                base_endurance: physical.map_or(0, |profile| profile.base_endurance),
                combat: combatant.mode() != 1,
                forward_motion: self
                    .world
                    .body(actor)
                    .ok()
                    .and_then(|body| body.locomotion_projection())
                    .map_or(0, |(_, drive)| drive.forward_motion),
                faster_regen: match self
                    .world
                    .properties(actor)
                    .and_then(|props| props.get(PropertyFamily::Int, 237))
                {
                    Some(PropertyValue::Int(rank)) => *rank,
                    _ => 0,
                },
            };
            let mut partial = recovery.partial;
            let mut reported = recovery.reported;
            let mut changes = [VitalMutation {
                actor,
                vital: EntityVital::Health,
                before: 0,
                after: 0,
            }; 3];
            let mut count = 0;
            for (i, (vital, id, key)) in POOLS.into_iter().enumerate() {
                let Some(pool) = combatant.vital(vital) else {
                    continue;
                };
                if recovery.rates[i] <= 0.0 || pool.current >= pool.maximum {
                    continue;
                }
                let enchantment = self.magic.registry(actor).map_or(1.0, |registry| {
                    bace_magic::single_stat_enchantment_modifiers(registry, 0x4008, key)
                        .iter()
                        .fold(1.0_f32, |value, entry| value * entry.spec.value)
                });
                let Some((gain, fraction)) =
                    player.tick(id, recovery.rates[i], enchantment, partial[i])
                else {
                    continue;
                };
                partial[i] = fraction;
                if gain > 0 {
                    let after = pool.current.saturating_add(gain).min(pool.maximum);
                    changes[count] = VitalMutation {
                        actor,
                        vital,
                        before: pool.current,
                        after,
                    };
                    reported[i].get_or_insert(pool.current);
                    count += 1;
                }
            }
            // Never consume the fractions or advance the heartbeat when public
            // health observations cannot accept the atomic batch.
            let applied = count == 0
                || match self.world.apply_vital_batch(&changes[..count], None) {
                    Ok(_) => true,
                    Err(WorldError::HealthBackpressure) => false,
                    Err(e) => return Err(e.into()),
                };
            if applied {
                recovery.partial = partial;
                recovery.reported = reported;
                recovery.next = tick.saturating_add(recovery.interval);
            }
        }
        let combatant = self
            .world
            .combatant(actor)
            .expect("accepted player vital owner");
        for (reported, (vital, _, _)) in recovery.reported.iter_mut().zip(POOLS) {
            let Some(before) = *reported else { continue };
            let Some(pool) = combatant.vital(vital) else {
                continue;
            };
            if before == pool.current
                || self.magic.try_queue_regeneration(
                    actor,
                    combatant.incarnation(),
                    vital,
                    before,
                    pool.current,
                    combatant.revision(),
                )
            {
                *reported = (vital == EntityVital::Stamina).then_some(pool.current);
            }
        }
        Ok(())
    }
}

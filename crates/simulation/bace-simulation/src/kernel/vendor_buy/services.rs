//! ACE 47edade3 Vendor.ApplyService casts on the buyer from the vendor.
//! Resolve one paid effect on the inventory owner to prevent charging for
//! a failed, unavailable or unsupported service. No sale item is generated.
use super::{Kernel, VendorBuyError as E, VendorBuyReservation};
use bace_entity::{EntityVital, VitalMutation};
use bace_magic::{SpellEffect, Vital, VitalState};
use bace_world::{VitalReservationDomain, VitalReservationToken};

fn token(operation: u64) -> VitalReservationToken {
    VitalReservationToken {
        domain: VitalReservationDomain::VendorService,
        operation,
    }
}

impl Kernel {
    pub(super) fn prepare_vendor_service(
        &mut self,
        ticket: &mut VendorBuyReservation,
        spell: &crate::PreparedMagicDefinition,
    ) -> Result<(), E> {
        let operation = ticket.inventory.operation;
        let actor = ticket.inventory.actor;
        match &spell.spell.spell.effect {
            SpellEffect::Boost {
                vital,
                minimum,
                maximum,
            } if *minimum > 0 && *maximum > 0 => {
                let vital = match vital {
                    Vital::Health => EntityVital::Health,
                    Vital::Stamina => EntityVital::Stamina,
                    Vital::Mana => EntityVital::Mana,
                };
                let pool = self.world.vital(actor, vital).map_err(|_| E::Stale)?;
                let low = *minimum.min(maximum);
                let high = *minimum.max(maximum);
                let mut random = self
                    .combat
                    .healing_stream(operation)
                    .map_err(|_| E::Invalid)?
                    .fork(b"vendor-boost", u64::from(ticket.vendor.0))
                    .map_err(|_| E::Invalid)?;
                let roll = low
                    + random
                        .below((high - low + 1) as u64)
                        .map_err(|_| E::Invalid)? as i32;
                let boost = bace_magic::boost(
                    VitalState {
                        current: pool.current,
                        maximum: pool.maximum,
                    },
                    low,
                    high,
                    roll,
                    f64::from(self.magic.healing_amount_modifier(actor)),
                )
                .map_err(|_| E::Invalid)?;
                if boost.before == boost.after {
                    return Err(E::Invalid);
                }
                self.world
                    .reserve_vitals(&[(actor, vital)], token(operation))
                    .map_err(|_| E::Busy)?;
                ticket.service_vital = Some(VitalMutation {
                    actor,
                    vital,
                    before: boost.before,
                    after: boost.after,
                });
            }
            SpellEffect::Enchantment(spec) if spec.beneficial => {}
            SpellEffect::Dispel(spec) if spec.harmful => {}
            _ => return Err(E::Unsupported),
        }
        if ticket.service_vital.is_none() {
            let patch = self
                .prepare_registry_spell(actor, spell, operation, ticket.vendor, b"vendor-dispel")
                .map_err(|_| E::Invalid)?
                .ok_or(E::Invalid)?;
            if patch.before == patch.after {
                return Err(E::Invalid);
            }
            ticket.service_spell = Some(patch);
        }
        self.validate_vendor_service(ticket)
    }

    pub(super) fn validate_vendor_service(&self, ticket: &VendorBuyReservation) -> Result<(), E> {
        if let Some(change) = ticket.service_spell.as_deref() {
            self.magic
                .validate_equipment_registries(std::slice::from_ref(change))
                .map_err(|_| E::Stale)?;
        }
        if let Some(vital) = ticket.service_vital {
            self.world
                .validate_vital_batch_reserved(&[vital], None, token(ticket.inventory.operation))
                .map_err(|_| E::Stale)?;
        }
        Ok(())
    }

    pub(super) fn adopt_vendor_service(&mut self, ticket: &VendorBuyReservation) -> Result<(), E> {
        if let Some(change) = ticket.service_spell.as_deref() {
            // The inventory transaction validated and released this registry
            // in the same synchronous commit. The buyer receives one event.
            self.magic
                .adopt_equipment_registries(std::slice::from_ref(change));
            self.registry_revisions
                .insert(change.actor, change.after_revision);
            if self.combat.physical_refresh_source(change.actor).is_some() {
                self.physical_refresh_dirty.insert(change.actor);
            }
        }
        if let Some(vital) = ticket.service_vital {
            self.world
                .apply_vital_batch_reserved(&[vital], None, token(ticket.inventory.operation))
                .map_err(|_| E::Stale)?;
            self.release_vendor_vital(ticket.inventory.operation);
            let index = match vital.vital {
                EntityVital::Health => 0,
                EntityVital::Stamina => 1,
                EntityVital::Mana => 2,
            };
            if let Some(seen) = self.player_world_seen.get_mut(&vital.actor)
                && let Some(pool) = &mut seen.vitals[index]
            {
                pool.current = vital.after;
            }
        }
        Ok(())
    }
    pub(super) fn release_vendor_vital(&mut self, operation: u64) {
        self.world.release_vitals(token(operation));
    }
}

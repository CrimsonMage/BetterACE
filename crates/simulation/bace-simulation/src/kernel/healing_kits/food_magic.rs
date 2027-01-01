//! Pinned ACE Food.ApplyConsumable, WorldObject_Magic.HandleCastSpell and
//! EnchantmentManager.BuildEntry. The item casts on its user without a resist
//! check, component burn, player mana payment or spell-duration augmentation.
use super::*;
use crate::{ItemExperienceRegistryChange, MagicEvent, PreparedMagicDefinition};
use bace_magic::{EnchantmentEntry, EnchantmentRegistry, SpellEffect};

impl Kernel {
    pub(super) fn prepare_food_spell(
        &self,
        actor: EntityId,
        spell: &PreparedMagicDefinition,
        operation: u64,
        item: EntityId,
    ) -> Result<Option<Arc<ItemExperienceRegistryChange>>, E> {
        if !self.inventory.owned(actor, item) {
            return Err(E::Content);
        }
        self.prepare_registry_spell(actor, spell, operation, item, b"food_dispel")
    }

    /// Caller has authenticated the spell's source (owned food or reserved vendor stock).
    pub(in crate::kernel) fn prepare_registry_spell(
        &self,
        actor: EntityId,
        spell: &PreparedMagicDefinition,
        operation: u64,
        item: EntityId,
        domain: &[u8],
    ) -> Result<Option<Arc<ItemExperienceRegistryChange>>, E> {
        let source = &spell.spell.spell;
        if actor == item
            || item.0 == 0
            || operation == 0
            || source.id == 0
            || !self.magic.registry_reserved(actor)
            || self.magic.registry_failure(actor).is_some()
        {
            return Err(E::Content);
        }
        let before = self.magic.registry(actor).ok_or(E::Content)?;
        let mut candidate = EnchantmentRegistry::restore(
            before.capacity(),
            before.revision(),
            before.entries().to_vec(),
        )
        .map_err(|_| E::Content)?;
        let event = match &source.effect {
            SpellEffect::Enchantment(spec) if spec.duration > 0. && spec.set_id.is_none() => {
                let entry = EnchantmentEntry {
                    spell: source.id,
                    caster: item.0,
                    school: source.school,
                    spec: spec.clone(),
                    start_time: 0.,
                    is_set_spell: false,
                    is_level8_aura: false,
                    metadata: spell.metadata.ok_or(E::Content)?,
                };
                let added = candidate
                    .add(entry, self.tick as f64 / 30., false)
                    .map_err(|_| E::Content)?;
                MagicEvent::Enchantment {
                    actor,
                    entry: added.entry,
                }
            }
            SpellEffect::Dispel(spec) => {
                // Food checks VerifyDispelPKStatus before consumption.
                if self.pk_timer_active(actor) {
                    return Err(E::RecentPk);
                }
                let mut random = self
                    .combat
                    .healing_stream(operation)
                    .map_err(|_| E::Content)?
                    .fork(domain, u64::from(item.0))
                    .map_err(|_| E::Content)?;
                let entries = crate::magic::Magic::apply_dispel(&mut candidate, spec, &mut random)
                    .map_err(|_| E::Content)?;
                if entries.is_empty() {
                    return Ok(None);
                }
                MagicEvent::EnchantmentsRemoved { actor, entries }
            }
            _ => return Err(E::Content),
        };
        let change = ItemExperienceRegistryChange {
            actor,
            capacity: before.capacity(),
            before_revision: before.revision(),
            before: before.entries().to_vec(),
            after_revision: candidate.revision(),
            after: candidate.into_entries(),
            events: vec![event],
        };
        self.validate_food_spell(actor, &change)?;
        Ok(Some(Arc::new(change)))
    }

    pub(super) fn validate_food_spell(
        &self,
        actor: EntityId,
        change: &ItemExperienceRegistryChange,
    ) -> Result<(), E> {
        if change.actor != actor {
            return Err(E::Receipt);
        }
        self.magic
            .validate_equipment_registries(std::slice::from_ref(change))
            .map_err(|_| E::Receipt)
    }

    pub(super) fn adopt_food_spell(
        &mut self,
        actor: EntityId,
        change: &ItemExperienceRegistryChange,
    ) -> Result<(), E> {
        self.validate_food_spell(actor, change)?;
        // The retained consumable response publishes the event exactly once.
        self.magic
            .adopt_equipment_registries(std::slice::from_ref(change));
        // The committed character revision includes this registry change.
        // Refresh derived physical qualities without a second dirty revision.
        self.registry_revisions.insert(actor, change.after_revision);
        if self.combat.physical_refresh_source(actor).is_some() {
            self.physical_refresh_dirty.insert(actor);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{food_fixture, food_use};
    use super::*;
    use bace_magic::{DispelSpec, EnchantmentSpec, MagicSchool, PreparedSpell};

    const PLAYER: EntityId = EntityId(1);
    const FOOD: EntityId = EntityId(10);

    // Native Intoxication I (3527) and Chewy Center (4206). The latter
    // has base mana 280, well above this player's full pool of 100.
    fn definition(dispel: bool) -> Arc<PreparedMagicDefinition> {
        let effect = if dispel {
            SpellEffect::Dispel(DispelSpec {
                minimum_power: 0,
                maximum_power: 335,
                minimum_count: 1,
                maximum_count: 3,
                harmful: true,
                beneficial: false,
                school: None,
            })
        } else {
            SpellEffect::Enchantment(EnchantmentSpec {
                category: 8,
                power: 130,
                duration: 300.,
                layer: 1,
                stat_type: 0x9001,
                stat_key: 4,
                value: -20.,
                beneficial: false,
                set_id: None,
            })
        };
        Arc::new(PreparedMagicDefinition {
            spell: crate::PreparedMagicSpell {
                spell: PreparedSpell {
                    id: if dispel { 4206 } else { 3527 },
                    school: if dispel {
                        MagicSchool::Life
                    } else {
                        MagicSchool::Creature
                    },
                    power: if dispel { 350 } else { 130 },
                    base_mana: if dispel { 280 } else { 50 },
                    range_constant: 0.,
                    range_per_skill: 0.,
                    harmful: !dispel,
                    resistable: true,
                    effect,
                },
                gestures: vec![],
                components: vec![],
                component_loss: 0.,
                component_modifiers: vec![],
                fast_resistable_pk_spell: false,
            },
            mana_modifier: 0,
            metadata: (!dispel).then(Default::default),
            formula_level: 0,
            category: if dispel { 250 } else { 8 },
            flags: if dispel { 136 } else { 146 },
            target_mask: 0,
        })
    }

    fn propose(kernel: &mut Kernel, dispel: bool) -> Result<HealingKitTicket, E> {
        let mut command = food_use(None, 0, Some(definition(dispel)));
        let Command::HealingKit(C::Use {
            item_revision,
            context,
            ..
        }) = &mut command
        else {
            unreachable!()
        };
        *item_revision = kernel.inventory.item(FOOD).unwrap().revision;
        context.sequence = *item_revision as u32;
        kernel.enqueue(command).unwrap();
        for _ in 0..30 {
            kernel.step().unwrap();
            if let Some(outcome) = kernel.take_healing_kit_outcome() {
                match outcome.result? {
                    D::MotionStarted { .. } => {}
                    D::Proposed(ticket) => return Ok(ticket),
                    other => panic!("unexpected food response {other:?}"),
                }
            }
        }
        panic!("food motion stalled")
    }

    fn commit(kernel: &mut Kernel, ticket: &HealingKitTicket) {
        let receipt = crate::InventoryReceipt {
            operation: ticket.operation,
            revisions: ticket
                .inventory
                .as_ref()
                .unwrap()
                .proposal
                .changes
                .iter()
                .map(|change| (change.after.id, change.after.revision))
                .collect(),
        };
        assert!(matches!(
            kernel
                .apply_healing_kit_command(C::Commit {
                    correlation: 11,
                    operation: ticket.operation,
                    receipt: Some(receipt)
                })
                .result,
            Ok(D::Committed(_))
        ));
    }

    #[test]
    fn item_cast_and_dispel_apply_only_with_their_own_stack_receipts() {
        let mut kernel = food_fixture();
        let ticket = propose(&mut kernel, false).unwrap();
        assert!(ticket.vitals.is_empty());
        assert!(matches!(
            kernel
                .apply_healing_kit_command(C::Commit {
                    correlation: 10,
                    operation: ticket.operation,
                    receipt: None
                })
                .result,
            Err(E::Receipt)
        ));
        assert!(kernel.magic.registry(PLAYER).unwrap().entries().is_empty());
        assert_eq!(kernel.inventory.item(FOOD).unwrap().stack, 2);
        commit(&mut kernel, &ticket);
        let entries = kernel.magic.registry(PLAYER).unwrap().entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            (entries[0].caster, entries[0].spec.duration),
            (FOOD.0, 300.)
        );
        let layer = entries[0].spec.layer;
        assert_eq!(kernel.inventory.item(FOOD).unwrap().stack, 1);
        // Wait for the drink animation's six-frame return to Ready.
        for _ in 0..8 {
            kernel.step().unwrap();
        }
        let dispel = propose(&mut kernel, true).unwrap();
        assert_eq!(kernel.magic.registry(PLAYER).unwrap().entries().len(), 1);
        assert!(
            matches!(dispel.spell_change.as_ref().unwrap().events.as_slice(),[MagicEvent::EnchantmentsRemoved{actor:PLAYER,entries}] if entries==&[(3527,layer)])
        );
        commit(&mut kernel, &dispel);
        assert!(kernel.magic.registry(PLAYER).unwrap().entries().is_empty());
        assert_eq!(
            kernel
                .world
                .vital(PLAYER, EntityVital::Mana)
                .unwrap()
                .current,
            100
        );
    }

    #[test]
    fn pk_timer_prevents_consumption_even_when_the_dispel_has_no_candidates() {
        let mut kernel = food_fixture();
        kernel
            .world
            .combatant_mut(PLAYER)
            .unwrap()
            .set_pk_activity_deadline(30.)
            .unwrap();
        assert!(matches!(propose(&mut kernel, true), Err(E::RecentPk)));
        assert_eq!(kernel.inventory.item(FOOD).unwrap().stack, 2);
        assert!(!kernel.magic.registry_reserved(PLAYER));
    }
}

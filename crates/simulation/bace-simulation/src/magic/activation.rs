//! One authenticated UseWithTarget spell. The effect may be shared, but neither
//! the item gesture nor permission to cast the spell enters the spellbook.
use super::*;

#[derive(Clone, Debug)]
pub struct ItemActivation {
    pub item: EntityId,
    pub revision: u64,
    pub template: u32,
    pub usable: u32,
    pub spell: u32,
    pub spellcraft: u32,
    pub gesture: u32,
    pub requirements: bace_inventory::ActivationRequirements,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActivationRecipient {
    Creature,
    Pending,
    Shield(EntityId),
    NoShield,
}

#[derive(Clone)]
pub(crate) struct ItemCast {
    pub source: Box<ItemActivation>,
    pub current: u32,
    pub target_incarnation: u64,
    pub(super) recipient: ActivationRecipient,
    pub program: Arc<PreparedMagicSpell>,
}

impl PreparedMagicDefinition {
    /// Player_Use.HandleActionUseWithTarget first checks the source and
    /// resolves a real target. Player_Magic.IsInvalidTarget uses the spell
    /// mask for Item Enchantment. The War bolt and Void ring have no mask.
    pub fn supports_creature_activation(&self) -> bool {
        use bace_magic::{MagicSchool, ProjectileShape};
        self.redirects_to_shield()
            || self.target_mask == 16
            || self.target_mask == 0
                && matches!(
                    self.spell.spell.school,
                    MagicSchool::War | MagicSchool::Void
                )
                && matches!(&self.spell.spell.effect, SpellEffect::Projectile(spec)
                    if matches!(spec.shape, ProjectileShape::Bolt | ProjectileShape::Ring))
    }

    // ACE Entity/Spell.IsImpenBaneType and WorldObject_Magic.cs:2096-2143.
    // The supported negative armor enchantment targets a creature's shield.
    pub(crate) fn redirects_to_shield(&self) -> bool {
        self.target_mask == 6
            && self.category == 161
            && self.spell.spell.school == bace_magic::MagicSchool::Item
            && self.spell.spell.harmful
            && self.flags & (4 | 8) == 0
            && matches!(&self.spell.spell.effect, SpellEffect::Enchantment(spec)
                if !spec.beneficial && spec.category == 161 && spec.stat_key == 28)
    }
}

impl Magic {
    /// Block release while either the targeted creature or the redirected
    /// shield is held. Ordinary casts only consult their own target clock.
    pub(super) fn release_recipient(
        &self,
        attempt: &Attempt,
        target: EntityId,
    ) -> ActivationRecipient {
        use ActivationRecipient as Recipient;
        let unavailable = |id| {
            self.registry_clocks
                .get(&id)
                .is_some_and(|c| c.reserved || c.error.is_some())
        };
        if unavailable(target) {
            return Recipient::Pending;
        }
        match attempt.item_cast.as_ref().map(|cast| cast.recipient) {
            Some(Recipient::Shield(id)) if unavailable(id) => Recipient::Pending,
            Some(recipient) => recipient,
            None => Recipient::Creature,
        }
    }

    pub(crate) fn item_program(
        &mut self,
        source: Box<ItemActivation>,
        current: u32,
        target_incarnation: u64,
        mut program: PreparedActorMagicProgram,
    ) -> Result<ItemCast, CastRejection> {
        let definition = &mut program.definition;
        if !definition.supports_creature_activation() {
            return Err(CastRejection::MissingAssets);
        }
        let recipient = if definition.redirects_to_shield() {
            ActivationRecipient::Pending
        } else {
            ActivationRecipient::Creature
        };
        let spell = &mut definition.spell;
        if spell.spell.id != source.spell
            || spell.gestures.len() != 1
            || !spell.components.is_empty()
            || !spell.component_modifiers.is_empty()
            || !program.portal_templates.is_empty()
            || program.destination_cells.len() > 1
            || program.projectile_shapes.len() > 1
        {
            return Err(CastRejection::MissingAssets);
        }
        let gesture = &spell.gestures[0];
        if source.gesture != 0 && gesture.gesture.motion != source.gesture
            || gesture.motion_chain.as_ref().is_some_and(|chain| {
                chain.motion != gesture.gesture.motion || chain.speed != 2. || !chain.is_rootless()
            })
        {
            return Err(CastRejection::MissingAssets);
        }
        let prepared = Arc::new(spell.clone());
        spell.gestures.clear();
        self.register_instant_definition(program.definition, program.projectile_shapes)?;
        Ok(ItemCast {
            source,
            current,
            target_incarnation,
            recipient,
            program: prepared,
        })
    }

    pub(crate) fn publish_item_debit(&mut self, actor: EntityId, cast: u64) {
        // Publish only once a matching reservation exists. A rejected source
        // must never leave the adapter polling for a nonexistent ticket.
        self.events.push_back(MagicEvent::ComponentsRequired {
            actor,
            cast,
            requirements: Vec::new(),
            consumed: Vec::new(),
            item_mana: true,
        });
    }
}

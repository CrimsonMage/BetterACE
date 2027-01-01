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

#[derive(Clone)]
pub(crate) struct ItemCast {
    pub source: Box<ItemActivation>,
    pub current: u32,
    pub target_incarnation: u64,
    pub program: Arc<PreparedMagicSpell>,
}

impl Magic {
    pub(crate) fn item_program(
        &mut self,
        source: Box<ItemActivation>,
        current: u32,
        target_incarnation: u64,
        mut program: PreparedActorMagicProgram,
    ) -> Result<ItemCast, CastRejection> {
        let definition = &mut program.definition;
        let spell = &mut definition.spell;
        if spell.spell.id != source.spell
            || spell.gestures.len() != 1
            || !spell.components.is_empty()
            || !spell.component_modifiers.is_empty()
            || definition.target_mask != 16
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

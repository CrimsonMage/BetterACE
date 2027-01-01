//! Select and prepare authored Wield and Unwield item continuations.
use super::*;
impl GameRuntime {
    pub(in crate::game_runtime::inventory) fn equipment_speeches<'a>(
        &self,
        items: impl IntoIterator<Item = &'a bace_storage_codec::ItemSaveV4>,
    ) -> Result<Vec<(EntityId, bace_emotes::ItemSpeech)>, String> {
        // The held item revision is stable across projection retries,
        // including any unrelated character revision recapture.
        let mut speeches = Vec::new();
        for item in items {
            use bace_emotes::{ItemSpeech, ItemTrigger};
            let trigger = match item.placement {
                ItemPlacementV2::World(_) | ItemPlacementV2::Contained { equipped: 0, .. } => {
                    ItemTrigger::Wield
                }
                ItemPlacementV2::Contained { .. } => ItemTrigger::Unwield,
                _ => continue,
            };
            let source = &item.entity.state;
            if !source.properties.emotes.iter().any(|s| {
                s.category == trigger as i32 && s.actions.first().is_some_and(|a| a.r#type == 8)
            }) {
                continue;
            }
            let id = EntityId(item.entity.object_id);
            let draw = |tag| {
                self.item_transition_draw(item.entity.mutation_revision, id, tag | trigger as u32)
            };
            if let Some(speech) = ItemSpeech::select(source, trigger, draw(0x100)?, draw(0x200)?) {
                speeches.push((id, speech));
            }
        }

        Ok(speeches)
    }
}
pub(in crate::game_runtime::inventory) fn attach_speeches(
    effects: &mut bace_simulation::PreparedEquipmentEffectInputs,
    speeches: Vec<(EntityId, bace_emotes::ItemSpeech)>,
    items: &[bace_storage_codec::ItemSaveV4],
    spells: &bace_dat::SpellTable,
    rows: &BTreeMap<u32, bace_content::SpellRowV1>,
) -> Result<(), String> {
    for (id, speech) in speeches {
        let source = items
            .iter()
            .find(|i| i.entity.object_id == id.0)
            .ok_or("speech item missing")?;
        let cast = match speech.continuation {
            Some(bace_emotes::ItemContinuation::Cast(spell)) => {
                Some(crate::generator_enchantments::item_instant_cast(
                    effects.actor,
                    id,
                    &source.entity.state,
                    spells,
                    rows,
                    spell,
                )?)
            }
            _ => None,
        };
        effects
            .items
            .iter_mut()
            .find(|p| p.item == id)
            .ok_or("speech inputs missing")?
            .speech = Some((speech, cast));
    }

    Ok(())
}

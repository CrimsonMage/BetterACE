//! ACE 47edade3 Creature_Equipment.cs:394,440–448 routes each known
//! non-proc spell to its target via Creature_Magic.cs:154–164. Keep
//! item-owned registry edits in the exact same transaction as the item.
use super::*;
use crate::ItemExperienceRegistryChange;
use bace_magic::EnchantmentRegistry;

impl Kernel {
    pub(super) fn death_item_registries(
        &self,
        actor: EntityId,
        lost: &[EntityId],
    ) -> Result<Vec<ItemExperienceRegistryChange>, E> {
        let Some(source) = self.combat.physical_refresh_source(actor) else {
            return Ok(Vec::new());
        };
        let mut patches = Vec::new();
        let mut rows = 0usize;
        for &item in lost {
            let Some(before) = self
                .magic
                .registry(item)
                .filter(|registry| !registry.entries().is_empty())
            else {
                continue;
            };
            let worn = source
                .equipment
                .iter()
                .find(|row| row.entity == item.0)
                .ok_or(E::MissingAssets)?;
            if self
                .inventory
                .item(item)
                .is_none_or(|i| i.template != worn.weenie.weenie_id)
            {
                return Err(E::Stale);
            }
            if let Some(patch) = local_patch(item, before, &worn.weenie)? {
                rows += patch.before.len();
                if rows > 4096 {
                    return Err(E::Capacity);
                }
                patches.push(patch);
            }
        }
        Ok(patches)
    }
}

pub(super) fn local_patch(
    item: EntityId,
    before: &EnchantmentRegistry,
    source: &bace_content::WeenieV1,
) -> Result<Option<ItemExperienceRegistryChange>, E> {
    let mut after = EnchantmentRegistry::restore(
        before.capacity(),
        before.revision(),
        before.entries().to_vec(),
    )
    .map_err(|_| E::Invalid)?;
    sets::remove_worn_spells(&mut after, item, Some(source), true)?;
    Ok(
        (after.revision() != before.revision()).then(|| ItemExperienceRegistryChange {
            actor: item,
            capacity: before.capacity(),
            before_revision: before.revision(),
            before: before.entries().to_vec(),
            after_revision: after.revision(),
            after: after.into_entries(),
            events: Vec::new(),
        }),
    )
}

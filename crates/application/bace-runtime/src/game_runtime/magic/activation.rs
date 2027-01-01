//! Retail UseWithTarget supplies only the two object IDs. Spell, mask, price
//! and motion all come from the owner's accepted item and native assets.
use super::*;
use bace_simulation::ItemActivation;
use bace_types::EntityId;
impl GameRuntime {
    pub(in crate::game_runtime) fn begin_item_spell(
        &mut self,
        key: SessionKey,
        context: ActionContext,
        item: EntityId,
        target: EntityId,
    ) -> Result<inventory::InventoryIngress, String> {
        use inventory::InventoryIngress as I;
        if self.magic_ingress_blocked(key)
            || self
                .magic
                .pending
                .values()
                .filter(|p| !matches!(p.phase, Phase::Active(_) | Phase::Terminal(_)))
                .count()
                >= self.limits.loading.min(STANDARD_PLAYER_LOADING)
        {
            return Ok(I::Blocked);
        }
        let row = self
            .online_saves
            .inventory_baseline(context.actor.0, item.0)
            .ok_or("activation baseline disappeared")?;
        let source = &row.entity.state;
        let int = |id| {
            source
                .properties
                .ints
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
        };
        let data = |id| {
            source
                .properties
                .data_ids
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
        };
        let Some(spell) = data(28).filter(|v| *v != 0) else {
            return Ok(I::Unsupported);
        };
        let usable = int(16).unwrap_or(0) as u32;
        if usable >> 16 == 0 {
            return Ok(I::Unsupported);
        }
        let request = CastRequest::Targeted { target, spell };
        let activation = match (
            int(106),
            int(94),
            crate::player_assets::prepare_item_activation_requirements(source),
        ) {
            (Some(skill), Some(16), Ok(requirements))
                if skill >= 0
                    && target.0 != 0
                    && matches!(usable, 0x600004 | 0x600008 | 0x0a0004) =>
            {
                Some(Box::new(ItemActivation {
                    item,
                    template: source.weenie_id,
                    revision: row.entity.mutation_revision,
                    spell,
                    gesture: data(27).unwrap_or(0),
                    spellcraft: skill as u32,
                    usable,
                    requirements,
                }))
            }
            _ => None,
        };
        let phase = if activation.is_some() {
            Phase::Capture
        } else {
            Phase::Terminal(CastOutcome {
                context,
                result: Err(CastRejection::InvalidTarget),
            })
        };
        let token = self.token()?;
        self.magic.pending.insert(
            key,
            Pending {
                context,
                request,
                activation,
                token,
                phase,
            },
        );
        Ok(I::Accepted)
    }
}

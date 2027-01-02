//! Cold immutable output candidates. Neither candidate is visible to the player
//! until the simulation chooses a branch and its exact save receipt arrives.
use super::*;
use bace_crafting::{
    CraftOutput, craft_result_template, crafted_quantity, prepare_trade_recipe_for_actor,
};
use bace_storage_codec::EntitySaveV1;
use bace_types::EntityId;

pub(in crate::game_runtime::crafting) enum Plan {
    Existing,
    Specialized {
        id: u32,
        template: Box<WeenieV1>,
        count: usize,
    },
    Trade {
        id: u32,
        success: Option<Box<WeenieV1>>,
        failure: Option<Box<WeenieV1>>,
    },
}

impl Plan {
    pub(in crate::game_runtime::crafting) fn count(&self) -> usize {
        match self {
            Self::Existing => 0,
            Self::Specialized { count, .. } => *count,
            Self::Trade {
                success, failure, ..
            } => usize::from(success.is_some()) + usize::from(failure.is_some()),
        }
    }
}

impl Catalog {
    pub(in crate::game_runtime::crafting) fn plan(
        &self,
        generation: &PackGeneration,
        source: u32,
        target: u32,
    ) -> Result<Plan, String> {
        if let Some((id, template)) = self.ammunition(generation, source, target)? {
            let count = self.ammunition_parts(id, &template)?.len();
            return Ok(Plan::Specialized {
                id,
                template: Box::new(template),
                count,
            });
        }
        let Some(row) = self
            .cookbook
            .get(&(source, target))
            .and_then(|id| self.recipes.get(id))
        else {
            return Ok(Plan::Existing);
        };
        // Exact cookbook matches only. Tinkering and insertion into a keyring
        // retain their own selection and validation policies.
        if row.salvage_type != 0
            || !matches!(row.skill, 0 | 37..=39)
            || (row.skill == 0 && row.success_w_c_i_d == 0)
        {
            return Ok(Plan::Existing);
        }
        let load = |id: u32| -> Result<Option<Box<WeenieV1>>, String> {
            if id == 0 {
                return Ok(None);
            }
            let PackLookup::Record(record) = generation
                .lookup(PackKey {
                    namespace: 1,
                    id: u64::from(id),
                })
                .map_err(|e| e.to_string())?
            else {
                return Err(format!("missing recipe result {id}"));
            };
            let template = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
            if template.weenie_id != id || !crate::stack_factory::plain_craft_result(&template) {
                return Err(format!("unsupported recipe result {id}"));
            }
            Ok(Some(Box::new(template)))
        };
        Ok(Plan::Trade {
            id: row.id,
            success: load(row.success_w_c_i_d)?,
            failure: load(row.fail_w_c_i_d)?,
        })
    }

    pub(in crate::game_runtime::crafting) fn bind(
        &self,
        plan: Plan,
        source: &WeenieV1,
        target: &WeenieV1,
        actor: EntityId,
        player: &WeenieV1,
        ids: &[u32],
    ) -> Result<(NativeRecipe, Vec<EntitySaveV1>), String> {
        if ids.len() != plan.count() {
            return Err("craft output identity count".into());
        }
        let (id, success, failure) = match plan {
            Plan::Existing => return Ok((self.prepare(source, target)?, vec![])),
            Plan::Specialized { id, template, .. } => {
                return self.bind_ammunition(id, &template, actor, ids);
            }
            Plan::Trade {
                id,
                success,
                failure,
            } => (id, success, failure),
        };
        let row = self.recipes.get(&id).ok_or("missing craft recipe")?;
        let rows = self.joined(id);
        let mut entities = Vec::with_capacity(ids.len());
        let mut craftsman = None;
        let mut prepare = |success: bool,
                           template: Option<Box<WeenieV1>>,
                           amount: u32|
         -> Result<Option<CraftOutput>, String> {
            let Some(mut template) = template else {
                return Ok(None);
            };
            if let Some(name) =
                craft_result_template(row, &rows, success, actor.0, player, &mut template)
                    .map_err(|e| format!("craft result modifier {e:?}"))?
            {
                craftsman = Some(name);
            }
            let amount = crafted_quantity(&template, amount)
                .map_err(|e| format!("craft result quantity {e:?}"))?;
            let fresh = ids[entities.len()];
            let stack = crate::stack_factory::prepare_craft_output(
                &template,
                self.revision,
                EntityId(fresh),
                amount,
                bace_inventory::ItemPlace::Contained {
                    container: actor,
                    slot: 0,
                    equipped: 0,
                },
            )?;
            if stack.item.unique || stack.item.structure.is_some() {
                return Err("craft output requires additional ownership state".into());
            }
            let output = describe(&stack.item);
            entities.push(stack.frozen.entity);
            Ok(Some(output))
        };
        let success = prepare(true, success, row.success_amount)?;
        let failure = prepare(false, failure, row.fail_amount)?;
        let native = prepare_trade_recipe_for_actor(
            row,
            self.revision,
            rows,
            success,
            failure,
            craftsman,
            Some(actor.0),
        )
        .map_err(|e| format!("trade skill recipe {id}: {e:?}"))?;
        Ok((native, entities))
    }
}

pub(super) fn describe(item: &bace_inventory::InventoryItem) -> CraftOutput {
    CraftOutput {
        structure: item.structure,
        id: item.id.0,
        template: item.template,
        amount: item.stack,
        maximum: item.maximum_stack,
        stack_key: item.stack_key,
        unit_burden: item.unit_burden,
        unit_value: item.unit_value,
        valid_wield: item.valid_wield,
        attuned: item.attuned,
    }
}

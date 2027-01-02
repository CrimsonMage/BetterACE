//! Accepted recipe namespaces only, prepared on bounded cold capacity.
use bace_content::*;
mod results;
use bace_crafting::{NativeRecipe, NativeRecipeRows, prepare_native_recipe};
use bace_storage_codec::{PackGeneration, PackKey, PackLookup};
use std::collections::BTreeMap;

pub(super) struct Catalog {
    revision: u64,
    cookbook: BTreeMap<(u32, u32), u32>,
    recipes: BTreeMap<u32, RecipeRowV1>,
    rows: BTreeMap<u32, JoinedRows>,
}

// Keep the imported primary-key order in each family. Index once on the
// cold worker so a UseWithTarget never scans or copies unrelated recipes.
#[derive(Default)]
struct JoinedRows {
    mods: Vec<RecipeModRowV1>,
    bool_mods: Vec<RecipeModsBoolRowV1>,
    did_mods: Vec<RecipeModsDIDRowV1>,
    float_mods: Vec<RecipeModsFloatRowV1>,
    iid_mods: Vec<RecipeModsIIDRowV1>,
    int_mods: Vec<RecipeModsIntRowV1>,
    string_mods: Vec<RecipeModsStringRowV1>,
    bool_requirements: Vec<RecipeRequirementsBoolRowV1>,
    did_requirements: Vec<RecipeRequirementsDIDRowV1>,
    float_requirements: Vec<RecipeRequirementsFloatRowV1>,
    iid_requirements: Vec<RecipeRequirementsIIDRowV1>,
    int_requirements: Vec<RecipeRequirementsIntRowV1>,
    string_requirements: Vec<RecipeRequirementsStringRowV1>,
}
impl Catalog {
    pub(super) fn matches_generation(&self, generation: &PackGeneration) -> bool {
        generation
            .revision()
            .checked_add(1)
            .is_some_and(|revision| revision == self.revision)
    }
    pub(super) fn load(generation: &PackGeneration) -> Result<Self, String> {
        let mut this = Self {
            // Domain confirmation revisions are nonzero; generation zero is a
            // legitimate accepted base pack, encoded as revision one.
            revision: generation
                .revision()
                .checked_add(1)
                .ok_or("crafting generation exhaustion")?,
            cookbook: BTreeMap::new(),
            recipes: BTreeMap::new(),
            rows: BTreeMap::new(),
        };
        let mut bytes = 0usize;
        let mut count = 0usize;
        // Recipes precede modifiers, which precede their typed children.
        let mut modifier_owner = BTreeMap::new();
        for (first, last) in [(24, 37), (16, 16)] {
            let mut cursor = Some(PackKey {
                namespace: first - 1,
                id: u64::MAX,
            });
            'scan: loop {
                let batch = generation.scan(cursor, 256).map_err(|e| e.to_string())?;
                if batch.is_empty() {
                    break;
                }
                for (key, lookup) in batch {
                    cursor = Some(key);
                    if key.namespace > last {
                        break 'scan;
                    }
                    if key.namespace < first {
                        return Err("crafting namespace order".into());
                    }
                    let PackLookup::Record(record) = lookup else {
                        continue;
                    };
                    count += 1;
                    bytes = bytes
                        .checked_add(record.bytes().len())
                        .ok_or("crafting byte overflow")?;
                    if count > 262144 || bytes > 64 * 1024 * 1024 {
                        return Err("crafting catalog capacity".into());
                    }
                    let row = bace_content_tools::decode_world_record(record.bytes())?;
                    if row.namespace() != key.namespace || row.id() != key.id {
                        return Err("crafting record identity".into());
                    }
                    use WorldRecordV1::*;
                    match row {
                        CookBook(row) => {
                            if !this.recipes.contains_key(&row.recipe_id) {
                                return Err(format!(
                                    "cookbook {} missing recipe {}",
                                    row.id, row.recipe_id
                                ));
                            }
                            // ACE WorldDatabaseWithEntityCache.GetAllCookbooks
                            // keeps the first mapping. Packs scan by cookbook ID.
                            this.cookbook
                                .entry((row.source_w_c_i_d, row.target_w_c_i_d))
                                .or_insert(row.recipe_id);
                        }
                        Recipe(row) => {
                            this.recipes.insert(row.id, row);
                        }
                        RecipeMod(row) => {
                            modifier_owner.insert(row.id, row.recipe_id);
                            this.join(row.recipe_id)?.mods.push(row);
                        }
                        RecipeModsBool(row) => this
                            .join_modifier(&modifier_owner, row.recipe_mod_id)?
                            .bool_mods
                            .push(row),
                        RecipeModsDID(row) => this
                            .join_modifier(&modifier_owner, row.recipe_mod_id)?
                            .did_mods
                            .push(row),
                        RecipeModsFloat(row) => this
                            .join_modifier(&modifier_owner, row.recipe_mod_id)?
                            .float_mods
                            .push(row),
                        RecipeModsIID(row) => this
                            .join_modifier(&modifier_owner, row.recipe_mod_id)?
                            .iid_mods
                            .push(row),
                        RecipeModsInt(row) => this
                            .join_modifier(&modifier_owner, row.recipe_mod_id)?
                            .int_mods
                            .push(row),
                        RecipeModsString(row) => this
                            .join_modifier(&modifier_owner, row.recipe_mod_id)?
                            .string_mods
                            .push(row),
                        RecipeRequirementsBool(row) => {
                            this.join(row.recipe_id)?.bool_requirements.push(row)
                        }
                        RecipeRequirementsDID(row) => {
                            this.join(row.recipe_id)?.did_requirements.push(row)
                        }
                        RecipeRequirementsFloat(row) => {
                            this.join(row.recipe_id)?.float_requirements.push(row)
                        }
                        RecipeRequirementsIID(row) => {
                            this.join(row.recipe_id)?.iid_requirements.push(row)
                        }
                        RecipeRequirementsInt(row) => {
                            this.join(row.recipe_id)?.int_requirements.push(row)
                        }
                        RecipeRequirementsString(row) => {
                            this.join(row.recipe_id)?.string_requirements.push(row)
                        }
                        _ => return Err("unexpected recipe namespace".into()),
                    }
                }
            }
        }
        Ok(this)
    }
    fn join(&mut self, id: u32) -> Result<&mut JoinedRows, String> {
        if !self.recipes.contains_key(&id) {
            return Err(format!("missing parent recipe {id}"));
        }
        Ok(self.rows.entry(id).or_default())
    }
    fn join_modifier(
        &mut self,
        owners: &BTreeMap<u32, u32>,
        id: u32,
    ) -> Result<&mut JoinedRows, String> {
        let recipe = owners
            .get(&id)
            .ok_or_else(|| format!("missing recipe modifier {id}"))?;
        self.join(*recipe)
    }
    pub(super) fn prepare(
        &self,
        source: &WeenieV1,
        target: &WeenieV1,
    ) -> Result<NativeRecipe, String> {
        let id = self
            .cookbook
            .get(&(source.weenie_id, target.weenie_id))
            .copied()
            .or_else(|| bace_crafting::select_equipment_recipe(source, target))
            .or_else(|| bace_crafting::select_new_tinkering_recipe(source, target))
            .ok_or("no compatible source recipe")?;
        if source.weenie_type == 44
            && target.weenie_type == 22
            && self.recipes.get(&id).is_some_and(|r| r.skill == 0)
        {
            return bace_crafting::prepare_keyring_recipe(
                &self.recipes[&id],
                self.revision,
                self.joined(id),
                None,
            )
            .map_err(|e| format!("keyring insertion {id}: {e:?}"));
        }
        if let Some(row) = self.recipes.get(&id)
            && row.skill == 0
            && row.salvage_type == 0
            && row.success_w_c_i_d == 0
            && row.fail_w_c_i_d == 0
        {
            return bace_crafting::prepare_equipment_recipe(
                row,
                self.revision,
                self.joined(id),
                source,
                target,
            )
            .map_err(|e| format!("equipment recipe {id}: {e:?}"));
        }
        self.prepare_id(id)
    }
    fn prepare_id(&self, id: u32) -> Result<NativeRecipe, String> {
        let recipe = self.recipes.get(&id).ok_or("accepted recipe is missing")?;
        if !matches!(recipe.salvage_type, 1 | 2) || !matches!(recipe.skill, 18 | 28 | 29 | 30) {
            return Err("recipe requires generic crafting chance/owner support".into());
        }
        prepare_native_recipe(recipe, self.revision, self.joined(id))
            .map_err(|e| format!("recipe {id} preparation: {e:?}"))
    }

    fn joined(&self, id: u32) -> NativeRecipeRows<'_> {
        self.rows
            .get(&id)
            .map_or_else(NativeRecipeRows::default, |rows| NativeRecipeRows {
                mods: &rows.mods,
                bool_mods: &rows.bool_mods,
                did_mods: &rows.did_mods,
                float_mods: &rows.float_mods,
                iid_mods: &rows.iid_mods,
                int_mods: &rows.int_mods,
                string_mods: &rows.string_mods,
                bool_requirements: &rows.bool_requirements,
                did_requirements: &rows.did_requirements,
                float_requirements: &rows.float_requirements,
                iid_requirements: &rows.iid_requirements,
                int_requirements: &rows.int_requirements,
                string_requirements: &rows.string_requirements,
            })
    }

    // Inspect the result on the cold worker before allocating an identity.
    pub(super) fn ammunition(
        &self,
        generation: &PackGeneration,
        source: u32,
        target: u32,
    ) -> Result<Option<(u32, WeenieV1)>, String> {
        let Some(row) = self
            .cookbook
            .get(&(source, target))
            .and_then(|id| self.recipes.get(id))
            .filter(|row| {
                (row.skill == 37
                    || (row.skill == 0
                        && source == 9295
                        && self.cookbook.contains_key(&(target, row.success_w_c_i_d))))
                    && row.salvage_type == 0
                    && row.success_w_c_i_d != 0
            })
        else {
            return Ok(None);
        };
        let PackLookup::Record(record) = generation
            .lookup(PackKey {
                namespace: 1,
                id: u64::from(row.success_w_c_i_d),
            })
            .map_err(|e| e.to_string())?
        else {
            return Err("ammunition result template missing".into());
        };
        let result = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
        if row.skill == 37
            && result.weenie_type != 5
            && !(result.weenie_type == 4 && result.weenie_id == 44371)
        {
            return Ok(None);
        }
        if result.weenie_id != row.success_w_c_i_d
            || !matches!((row.skill, result.weenie_type), (37, 5 | 4) | (0, 22))
        {
            return Err("unsupported Fletching result".into());
        }
        Ok(Some((row.id, result)))
    }

    // ACE World 0.9.295 recipes 4470 and 4472 yield 1,000 barbed
    // missiles against MaxStackSize 250. Preserve both the award and
    // the inventory invariant by requiring room for four distinct stacks.
    pub(super) fn ammunition_parts(
        &self,
        id: u32,
        template: &WeenieV1,
    ) -> Result<Vec<u32>, String> {
        let total = self
            .recipes
            .get(&id)
            .ok_or("missing ammunition recipe")?
            .success_amount;
        if template.weenie_type == 22 && total == 1 {
            return Ok(vec![1]);
        }
        let limit = template
            .properties
            .ints
            .iter()
            .find(|p| p.id == 11)
            .and_then(|p| u32::try_from(p.value).ok())
            .filter(|n| *n > 0)
            .ok_or("invalid ammunition maximum")?;
        let count = total.div_ceil(limit);
        if !(1..=4).contains(&count) {
            return Err("ammunition stack capacity".into());
        }
        Ok((0..count).map(|i| limit.min(total - i * limit)).collect())
    }
    pub(super) fn bind_ammunition(
        &self,
        id: u32,
        template: &WeenieV1,
        actor: bace_types::EntityId,
        ids: &[u32],
    ) -> Result<(NativeRecipe, Vec<bace_storage_codec::EntitySaveV1>), String> {
        let row = self.recipes.get(&id).ok_or("missing ammunition recipe")?;
        let parts = self.ammunition_parts(id, template)?;
        if ids.len() != parts.len() {
            return Err("ammunition identity count".into());
        }
        let mut entities = Vec::with_capacity(ids.len());
        let mut outputs = Vec::with_capacity(ids.len());
        for (slot, (&fresh, amount)) in ids.iter().zip(parts).enumerate() {
            let stack = crate::stack_factory::prepare_craft_output(
                template,
                self.revision,
                bace_types::EntityId(fresh),
                amount,
                bace_inventory::ItemPlace::Contained {
                    container: actor,
                    slot: slot as u32,
                    equipped: 0,
                },
            )?;
            let item = stack.item;
            if !matches!(
                (template.weenie_type, item.structure, item.valid_wield),
                (5, None, 0x800000) | (4, None, 0x400000) | (22, Some(1), 0)
            ) || item.unique
            {
                return Err("unsupported ammunition properties".into());
            }
            outputs.push(results::describe(&item));
            entities.push(stack.frozen.entity);
        }
        let recipe = if template.weenie_type == 22 {
            bace_crafting::prepare_keyring_recipe(
                row,
                self.revision,
                self.joined(id),
                outputs.pop(),
            )
        } else {
            bace_crafting::prepare_ammunition_recipe(row, self.revision, self.joined(id), outputs)
        }
        .map_err(|e| format!("ammunition recipe {id}: {e:?}"))?;
        Ok((recipe, entities))
    }
}

#[cfg(test)]
mod tests;

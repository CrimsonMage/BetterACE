//! Bind CreateTinkeringTool to a single accepted owner snapshot. The domain
//! preview bounds cold work. The simulation independently decides and reserves.
use super::*;
use bace_crafting::{SalvageBag, SalvageInput, SalvageRequest, SalvageSkills, SalvageTool};
use bace_inventory::ItemPlace;
use bace_simulation::{PlayerReadSnapshot, SalvageCommandInput};
use bace_storage_codec::{EntitySaveV1, PackGeneration, PackKey, PackLookup};
use bace_types::EntityId;
use bace_wire::WeenieError;
use std::collections::BTreeSet;
mod projection;
#[cfg(test)]
mod tests;

const UST: u32 = 20646;
const TINKERING_MATERIAL: i32 = 0x4000_0000;

// ACE Player_Crafting.MaterialSalvage. Generic material classes have no bag.
const BAG_CLASSES: [u32; 78] = [
    0, 20983, 21067, 0, 20987, 20992, 21076, 20994, 20995, 0, 21034, 21035, 21036, 21037, 21038,
    21039, 21040, 21041, 21043, 21044, 21046, 21048, 21049, 21050, 21051, 21053, 21054, 21056,
    21057, 21058, 21060, 21062, 21064, 21065, 21066, 21069, 21070, 21071, 21072, 21074, 21078,
    21079, 21081, 21082, 21083, 21084, 21085, 21086, 21087, 21088, 21089, 21055, 21059, 20981,
    21052, 20991, 0, 21042, 20982, 21045, 20984, 20986, 21068, 21077, 20993, 0, 20980, 20985,
    21061, 21063, 21073, 21075, 0, 21047, 20988, 20989, 20990, 21080,
];

pub(super) struct State {
    items: Vec<u32>,
    error: WeenieError,
    cold: Option<Job<Cold>>,
    pub(super) assets: Option<Assets>,
}
pub(super) struct Assets {
    pub(super) products: Vec<EntitySaveV1>,
    appearance: crate::player_entry::PreparedEntryAppearanceAssets,
}
type Cold = Result<(SalvageCommandInput, Assets), (String, Vec<u32>)>;

impl State {
    pub(super) fn new(items: Vec<u32>) -> Self {
        Self {
            items,
            error: WeenieError::ItemsAttemptingToSalvageIsInvalid,
            cold: None,
            assets: None,
        }
    }
    pub(super) fn validate_request(&self, tool: u32, actor: u32) -> Phase {
        let mut seen = BTreeSet::from([0, u32::MAX, actor, tool]);
        if matches!(tool, 0 | u32::MAX)
            || tool == actor
            || self.items.len() > 300
            || self.items.iter().any(|id| !seen.insert(*id))
        {
            return Phase::Failed("invalid or duplicate salvage identities".into());
        }
        Phase::Capture
    }

    fn capture(
        &mut self,
        online: &OnlinePlayerSaveService,
        snapshot: &PlayerReadSnapshot,
        unix: u64,
        tool: u32,
        operation_id: [u8; 16],
    ) -> Result<(SalvageCommandInput, Vec<SalvageBag>), String> {
        let actor = snapshot.binding().actor.0;
        let inventory: BTreeMap<_, _> = snapshot.items().iter().map(|i| (i.id.0, i)).collect();
        // Never resolve a guessed world ID or another character's inventory.
        let Some(ust) = inventory.get(&tool).filter(|i| i.template == UST) else {
            self.error = WeenieError::NotASalvageTool;
            return Err("not a carried UST".into());
        };
        if ust.trade_reserved {
            self.error = WeenieError::YouCannotSalvageItemsInTrading;
            return Err("salvage tool in trade".into());
        }
        let rows = online.captured_inventory_baselines(snapshot)?;
        let rows: BTreeMap<_, _> = rows
            .iter()
            .map(|row| (row.entity.object_id, &row.entity))
            .collect();
        if rows
            .get(&tool)
            .is_none_or(|row| row.state.weenie_id != UST || row.mutation_revision != ust.revision)
        {
            self.error = WeenieError::YouDoNotOwnThatSalvageTool;
            return Err("unowned salvage tool".into());
        }
        let mut items = Vec::with_capacity(self.items.len());
        for id in &self.items {
            // ACE Player.HandleSalvaging skips missing/foreign identities.
            let Some(item) = inventory.get(id) else {
                continue;
            };
            let Some(row) = rows.get(id) else { continue };
            if row.state.weenie_id != item.template || row.mutation_revision != item.revision {
                return Err("stale salvage item".into());
            }
            let props = &row.state.properties;
            let int = |id| {
                props
                    .ints
                    .iter()
                    .find(|p| p.id == id)
                    .map_or(0, |p| p.value)
            };
            let nonnegative = |id| u32::try_from(int(id)).unwrap_or(0);
            items.push(SalvageInput {
                id: *id,
                owner: actor,
                revision: item.revision,
                stack: item.stack,
                material: nonnegative(131),
                raw_workmanship: nonnegative(105),
                value: nonnegative(19),
                retained: props.bools.iter().any(|p| p.id == 91 && p.value),
                equipped: !matches!(item.place, ItemPlace::Contained { equipped: 0, .. }),
                in_trade: item.trade_reserved,
                reserved: item.active_pet || item.is_container,
                is_salvage: int(1) == TINKERING_MATERIAL,
                structure: item.structure.unwrap_or(0),
                num_items: nonnegative(170),
            });
        }
        let baseline = online.baseline(actor).ok_or("salvage actor missing")?.0;
        let saved = crate::player_saves::freeze_player_snapshot(baseline, snapshot, unix)
            .map_err(|e| e.to_string())?;
        let skill = |id| {
            snapshot
                .skill_values()
                .iter()
                .find(|s| s.skill == id)
                .map_or(0, |s| s.current)
        };
        let skills = SalvageSkills {
            salvaging: skill(40),
            armor: skill(29),
            weapon: skill(28),
            magic_item: skill(30),
            item: skill(18),
            augmentations: saved
                .player
                .entity
                .state
                .properties
                .ints
                .iter()
                .find(|p| p.id == 235)
                .map_or(0, |p| p.value),
        };
        let tool = SalvageTool {
            id: tool,
            owner: actor,
            revision: ust.revision,
            is_ust: true,
            reserved: false,
        };
        let actor_revision = snapshot.character().progression().revision();
        let bag_templates = Arc::new(
            BAG_CLASSES
                .iter()
                .enumerate()
                .filter(|(_, id)| **id != 0)
                .map(|(i, id)| (i as u32, *id))
                .collect(),
        );
        let preview = bace_crafting::propose_salvage(SalvageRequest {
            actor,
            actor_revision,
            operation_id,
            tool,
            skills,
            items: &items,
            bag_templates: &bag_templates,
            free_slots: 300,
        })
        .map_err(|e| format!("salvage preview: {e:?}"))?;
        Ok((
            SalvageCommandInput {
                actor_revision,
                operation_id,
                tool,
                skills,
                items,
                bag_templates,
                generated: vec![],
            },
            preview.bags,
        ))
    }
}

fn ready_command(context: ActionContext, input: SalvageCommandInput) -> Phase {
    Phase::Ready(Box::new(CraftingCommand {
        correlation: 0,
        action: CraftingCommandKind::Salvage {
            context,
            input: Box::new(input),
        },
    }))
}

impl GameRuntime {
    pub(super) fn poll_salvage(&mut self) {
        let Some(p) = self.crafting.pending.as_mut() else {
            return;
        };
        let Some(state) = p.salvage.as_mut() else {
            return;
        };
        if let Some(result) = ready(&mut state.cold) {
            match result {
                Ok((input, assets)) => {
                    for result in &assets.products {
                        self.crafting.unused_ids.remove(&result.object_id);
                    }
                    state.assets = Some(assets);
                    p.phase = ready_command(p.context, input);
                }
                Err((e, ids)) => {
                    self.crafting.unused_ids.extend(ids);
                    p.phase = Phase::Failed(e);
                }
            }
            return;
        }
        let Phase::Captured(snapshot, unix) = &p.phase else {
            return;
        };
        let (mut input, bags) =
            match state.capture(&self.online_saves, snapshot, *unix, p.source, p.operation) {
                Ok(v) => v,
                Err(e) => {
                    p.phase = Phase::Failed(e);
                    return;
                }
            };
        if bags.is_empty() {
            p.phase = ready_command(p.context, input);
            return;
        }
        let count = bags.len();
        let generation = self.bootstrap.pack.generation.clone();
        let manifest = self.bootstrap.assets.clone();
        let store = self.bootstrap.store.clone();
        let mut ids: Vec<_> = self
            .crafting
            .unused_ids
            .iter()
            .copied()
            .take(count)
            .collect();
        state.cold = Some(Box::pin(async move {
            let prepared = async {
                if ids.len() < count {
                    ids.extend(
                        store
                            .allocate_dynamic_ids((count - ids.len()) as u16)
                            .await
                            .map_err(|e| e.to_string())?,
                    );
                }
                let reserved = ids.clone();
                tokio::task::spawn_blocking(move || {
                    let products = prepare_products(&generation, &mut input, &bags, &reserved)?;
                    let mut verified =
                        crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                    let objects = products.iter().map(|p| &p.state).collect::<Vec<_>>();
                    let appearance = verified.prepare_entry_appearance(&objects)?;
                    Ok((
                        input,
                        Assets {
                            products,
                            appearance,
                        },
                    ))
                })
                .await
                .map_err(|e| e.to_string())?
            }
            .await;
            prepared.map_err(|e| (e, ids))
        }));
        p.phase = Phase::Preparing;
    }
}

fn prepare_products(
    generation: &PackGeneration,
    input: &mut SalvageCommandInput,
    bags: &[SalvageBag],
    ids: &[u32],
) -> Result<Vec<EntitySaveV1>, String> {
    if ids.len() != bags.len() {
        return Err("salvage allocation count".into());
    }
    let revision = generation
        .revision()
        .checked_add(1)
        .ok_or("salvage generation exhausted")?;
    let mut products = Vec::with_capacity(bags.len());
    let mut generated = Vec::with_capacity(bags.len());
    for (slot, (bag, id)) in bags.iter().zip(ids).enumerate() {
        let PackLookup::Record(record) = generation
            .lookup(PackKey {
                namespace: 1,
                id: bag.template.into(),
            })
            .map_err(|e| e.to_string())?
        else {
            return Err("salvage material template missing".into());
        };
        let mut template = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
        let int = |id| {
            template
                .properties
                .ints
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
        };
        if template.weenie_id != bag.template
            || template.weenie_type != 44
            || int(1) != Some(TINKERING_MATERIAL)
            || int(131) != Some(bag.material as i32)
        {
            return Err("salvage material template mismatch".into());
        }
        // Int15 is also read on relog. Never let the template's default unit
        // price replace the salvaged value when the character enters again.
        for (key, value) in [
            (15, bag.value),
            (19, bag.value),
            (92, bag.units),
            (105, bag.raw_workmanship),
            (170, bag.num_items),
        ] {
            crate::game_inventory::set(
                &mut template.properties.ints,
                key,
                i32::try_from(value).map_err(|_| "salvage property overflow")?,
            );
        }
        let place = ItemPlace::Contained {
            container: EntityId(input.tool.owner),
            slot: slot as u32,
            equipped: 0,
        };
        let mut prepared = crate::stack_factory::prepare_craft_output(
            &template,
            revision,
            EntityId(*id),
            1,
            place,
        )?;
        prepared.item.revision = 1;
        generated.push(prepared.item);
        products.push(prepared.frozen.entity);
    }
    input.generated = generated;
    Ok(products)
}

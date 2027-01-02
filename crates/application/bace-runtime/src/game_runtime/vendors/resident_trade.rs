//! Prepare commerce from the resident shop generation and exact owned items.
use super::{ResidentStock, buy_preparation::Prepared};
use crate::{game_inventory::FrozenInventoryItem, region_activation::VerifiedRegionAssets};
use bace_content::WeenieV1;
use bace_inventory::ItemPlace;
use bace_simulation::{ResidentVendorOrder, VendorBuyRequest, VendorBuySource, VendorSaleItem};
use bace_storage_codec::{EntitySaveV1, PackGeneration, PackKey, PackLookup};
use bace_types::EntityId;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const PYREALS: u32 = 273;
const MAX_GRANTS: usize = 64;

pub(super) struct Plan {
    shop: Arc<ResidentStock>,
    source: VendorBuySource,
    order: ResidentVendorOrder,
    grants: Vec<(Arc<WeenieV1>, Option<u8>, u32)>,
}

impl Plan {
    pub(super) fn prepare(
        shop: Arc<ResidentStock>,
        vendor: &WeenieV1,
        generation: &Arc<PackGeneration>,
        manifest: &crate::region_activation::RegionAssetManifest,
        requests: &[VendorBuyRequest],
        selling: bool,
        owned: &[FrozenInventoryItem],
    ) -> Result<Self, String> {
        if requests.is_empty() || requests.len() > MAX_GRANTS {
            return Err("vendor transaction item count".into());
        }
        let source = VendorBuySource {
            vendor_expected_version: shop.batch.vendor_expected_version,
            revision: shop.batch.source_revision,
            hash: shop.batch.source_hash,
            sell_rate: vendor
                .properties
                .floats
                .iter()
                .find(|p| p.id == 38)
                .map(|p| p.value),
        };
        let currency = if selling {
            PYREALS
        } else {
            shop.listing
                .alternate_currency
                .as_ref()
                .map_or(PYREALS, |c| c.class_id)
        };
        let mut service = None;
        let mut grants = Vec::new();
        let mut seen = BTreeSet::new();
        let sale = if selling {
            let by_id: BTreeMap<_, _> = owned
                .iter()
                .map(|row| (row.entity.object_id, row))
                .collect();
            let rate = vendor
                .properties
                .floats
                .iter()
                .find(|p| p.id == 37)
                .map(|p| p.value);
            let mut sales = Vec::with_capacity(requests.len());
            let mut payout = 0u32;
            for request in requests {
                if !seen.insert(request.stock_id) {
                    return Err("duplicate vendor sale item".into());
                }
                let item = by_id
                    .get(&request.stock_id)
                    .ok_or("vendor sale ownership")?;
                let state = &item.entity.state;
                let stack = int(state, 12).unwrap_or(1);
                let value = int(state, 19).unwrap_or(0);
                let types = int(state, 1).unwrap_or(0) as u32;
                if stack <= 0
                    || request.amount != stack
                    || value <= 0
                    || state.weenie_id == PYREALS
                    || types & shop.listing.merchandise_types == 0
                    || flag(state, 69) == Some(false)
                    || flag(state, 91) == Some(true)
                    || !matches!(
                        item.placement,
                        Some(bace_storage_codec::ItemPlacementV2::Contained { equipped: 0, .. })
                    )
                {
                    return Err("vendor item is not eligible for this sale".into());
                }
                let price =
                    bace_simulation::vendor_buy_cost(Some(value), rate, types == 0x0004_0000)
                        .map_err(|e| format!("vendor payout: {e:?}"))? as u32;
                payout = payout
                    .checked_add(price)
                    .filter(|value| *value <= i32::MAX as u32)
                    .ok_or("vendor sale payout overflow")?;
                let prepared = crate::generator_items::prepare_inventory_item(
                    state,
                    EntityId(request.stock_id),
                    item.entity.mutation_revision,
                    ItemPlace::Contained {
                        container: EntityId(1),
                        slot: 0,
                        equipped: 0,
                    },
                )?;
                if prepared.0.is_container || prepared.0.active_pet {
                    return Err("vendor sale requires a packed leaf item".into());
                }
                sales.push(VendorSaleItem {
                    item: EntityId(request.stock_id),
                    revision: item.entity.mutation_revision,
                    stack: stack as u32,
                    unit_value: prepared.0.unit_value,
                });
            }
            let PackLookup::Record(record) = generation
                .lookup(PackKey {
                    namespace: 1,
                    id: PYREALS.into(),
                })
                .map_err(|e| e.to_string())?
            else {
                return Err("Pyreal template unavailable".into());
            };
            let template = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
            split(&mut grants, Arc::new(template), None, payout)?;
            Some((sales, payout))
        } else {
            let entries: BTreeMap<_, _> = shop
                .batch
                .entries
                .iter()
                .map(|e| (e.tree.root.0, e))
                .collect();
            for request in requests {
                if request.amount <= 0 || !seen.insert(request.stock_id) {
                    return Err("invalid vendor buy quantity or duplicate stock".into());
                }
                let entry = entries
                    .get(&request.stock_id)
                    .ok_or("vendor stock changed")?;
                let template = &entry.tree.template;
                if !entry.tree.items.is_empty()
                    || if template.weenie_type == 21 {
                        !matches!(entry.tree.containers.as_slice(),[bag] if bag.id==entry.tree.root)
                    } else {
                        !entry.tree.containers.is_empty()
                    }
                    || matches!(template.weenie_type, 10 | 12 | 15 | 20 | 61 | 69 | 71)
                {
                    return Err("vendor purchase requires default leaf stock".into());
                }
                if flag(template, 51) == Some(true) {
                    if requests.len() != 1 || request.amount != 1 || template.weenie_type != 1 {
                        return Err("vendor service requires a single supported spell".into());
                    }
                    let spell = template
                        .properties
                        .data_ids
                        .iter()
                        .find(|p| p.id == 28 && p.value != 0)
                        .ok_or("vendor service missing SpellDID")?
                        .value;
                    let mut assets = crate::server_magic_assets::ServerMagicAssets::open(manifest)?;
                    let prepared =
                        assets.prepare(&crate::server_magic_assets::ServerMagicWork {
                            token: 1,
                            actor: shop.batch.vendor,
                            source_revision: 0,
                            source: entry.tree.template.clone(),
                            generation: generation.clone(),
                            spell,
                            instant: true,
                            motion: None,
                        })?;
                    service = Some(Arc::new(prepared.spell.definition));
                    continue;
                }
                split(
                    &mut grants,
                    template.clone(),
                    Some(4),
                    request.amount as u32,
                )?;
            }
            None
        };
        Ok(Self {
            shop,
            source,
            order: ResidentVendorOrder {
                currency,
                sale,
                service,
            },
            grants,
        })
    }

    pub(super) fn count(&self) -> u16 {
        self.grants.len() as u16
    }

    pub(super) fn materialize(
        self,
        actor: EntityId,
        ids: Vec<u32>,
        assets: &mut VerifiedRegionAssets,
        unix_millis: u64,
    ) -> Result<Prepared, String> {
        if self.grants.is_empty() != self.order.service.is_some() || self.grants.len() != ids.len()
        {
            return Err("vendor grant allocation count".into());
        }
        let operation_id = match ids.first() {
            Some(id) => format!("resident-trade-{}-{}", actor.0, id),
            None => {
                use rand_core::{OsRng, RngCore};
                let mut bytes = [0; 16];
                OsRng
                    .try_fill_bytes(&mut bytes)
                    .map_err(|e| e.to_string())?;
                format!(
                    "vendor-service-{}-{:032x}",
                    actor.0,
                    u128::from_le_bytes(bytes)
                )
            }
        };
        let mut inventory = Vec::with_capacity(ids.len());
        let mut fresh = Vec::with_capacity(ids.len());
        for ((template, source_destination, stack), id) in self.grants.into_iter().zip(ids) {
            let mut state = (*template).clone();
            bace_inventory::lifespan::stamp_new(&mut state, unix_millis);
            if int(&state, 11).unwrap_or(0) > 0 {
                let unit = int(&state, 15).unwrap_or(0);
                if unit < 0 {
                    return Err("vendor grant negative unit value".into());
                }
                crate::game_inventory::set(&mut state.properties.ints, 12, stack as i32);
                let value = unit
                    .checked_mul(stack as i32)
                    .ok_or("vendor grant value overflow")?;
                crate::game_inventory::set(&mut state.properties.ints, 19, value);
            }
            state
                .properties
                .instance_ids
                .retain(|p| ![1, 2, 3, 6].contains(&p.id));
            state.properties.positions.retain(|p| p.id != 1);
            let (mut item, container) = crate::generator_items::prepare_inventory_item(
                &state,
                EntityId(id),
                1,
                ItemPlace::Contained {
                    container: actor,
                    slot: 0,
                    equipped: 0,
                },
            )?;
            super::buy_preparation::prepare_bag(&state, &mut item, container.as_ref())?;
            if item.stack != stack {
                return Err("vendor grant is not a leaf of the prepared quantity".into());
            }
            inventory.push(item);
            fresh.push(FrozenInventoryItem {
                corpse: None,
                construction: None,
                source_destination,
                enchantments: vec![],
                entity: EntitySaveV1 {
                    object_id: id,
                    mutation_revision: 0,
                    template_revision: self.source.revision,
                    state,
                },
                placement: None,
                persisted_version: 0,
            });
        }
        let sources = fresh
            .iter()
            .map(|item| &item.entity.state)
            .collect::<Vec<_>>();
        let appearance = assets.prepare_entry_appearance(&sources)?;
        Ok(Prepared {
            source: self.source,
            state: None,
            resident: Some(self.order),
            listing: self.shop.listing.clone(),
            inventory,
            fresh,
            appearance,
            operation_id,
        })
    }
}

fn split(
    grants: &mut Vec<(Arc<WeenieV1>, Option<u8>, u32)>,
    template: Arc<WeenieV1>,
    destination: Option<u8>,
    mut count: u32,
) -> Result<(), String> {
    let maximum = int(&template, 11).unwrap_or(0);
    if maximum < 0 {
        return Err("vendor invalid max stack".into());
    }
    while count > 0 {
        if grants.len() >= MAX_GRANTS {
            return Err("vendor transaction grant capacity".into());
        }
        let stack = count.min(maximum.max(1) as u32);
        count -= stack;
        grants.push((template.clone(), destination, stack));
    }
    Ok(())
}

fn int(source: &WeenieV1, id: u32) -> Option<i32> {
    source
        .properties
        .ints
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.value)
}

fn flag(source: &WeenieV1, id: u32) -> Option<bool> {
    source
        .properties
        .bools
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.value)
}

pub(super) fn freeze(
    ticket: &bace_simulation::VendorBuyReservation,
    snapshot: &bace_simulation::PlayerReadSnapshot,
    online: &crate::online_player_saves::OnlinePlayerSaveService,
    prepared: &mut Prepared,
    unix: u64,
) -> Result<bace_persistence::PlacementOperation, String> {
    use crate::game_inventory::{InventoryFreezeInput, freeze_inventory, set};
    let actor = ticket.inventory.actor.0;
    let (baseline, version, lease) = online
        .baseline(actor)
        .ok_or("vendor player baseline missing")?;
    let mut player = crate::player_saves::freeze_player_operation_baseline(
        baseline,
        snapshot,
        bace_simulation::PlayerSnapshotOperation::VendorBuy(ticket.inventory.operation),
        ticket.actor_revision,
        unix,
    )
    .map_err(|e| e.to_string())?;
    if let Some(change) = &ticket.service_spell {
        let before = snapshot
            .enchantments()
            .ok_or("vendor service registry missing")?;
        if change.actor.0 != actor
            || before.revision() != change.before_revision
            || before.entries() != change.before
        {
            return Err("vendor service registry mismatch".into());
        }
        player.enchantments = change
            .after
            .iter()
            .map(crate::enchantment_saves::freeze_enchantment)
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
    }
    if let Some(change) = ticket.service_vital {
        crate::portal_saves::apply_vital(&mut player, change).map_err(|e| e.to_string())?;
    }
    let mut items = online.operation_inventory_baselines(snapshot)?;
    let balance = |template: u32| -> Result<u32, String> {
        let before = snapshot
            .items()
            .iter()
            .filter(|i| i.template == template)
            .try_fold(0i64, |sum, item| sum.checked_add(i64::from(item.stack)))
            .ok_or("vendor balance overflow")?;
        let after = ticket
            .inventory
            .proposal
            .changes
            .iter()
            .filter(|c| c.after.template == template)
            .try_fold(before, |sum, c| {
                sum.checked_add(
                    i64::from(c.after.stack) - c.before.as_ref().map_or(0, |i| i64::from(i.stack)),
                )
            })
            .ok_or("vendor balance delta overflow")?;
        u32::try_from(after).map_err(|_| "vendor balance range".to_owned())
    };
    let coins = i32::try_from(balance(PYREALS)?).map_err(|_| "vendor coin value range")?;
    set(&mut player.player.entity.state.properties.ints, 20, coins);
    set(
        &mut player.player.entity.state.properties.ints,
        5,
        i32::try_from(ticket.inventory.proposal.actor_burden).map_err(|_| "vendor burden range")?,
    );
    if let Some(currency) = &mut prepared.listing.alternate_currency {
        let order = prepared
            .resident
            .as_ref()
            .ok_or("vendor currency settlement terms")?;
        let spent = if order.sale.is_none() {
            ticket.quote.total_cost
        } else {
            0
        };
        // Pinned ApproachVendor adds the current purchase's spent amount. An
        // ordinary open reports the actual balance from the simulation.
        currency.amount = balance(currency.class_id)?
            .checked_add(spent)
            .ok_or("vendor currency listing range")?;
    }
    player.player.entity.mutation_revision = ticket
        .actor_revision
        .checked_add(1)
        .ok_or("vendor actor revision")?;
    let after = bace_persistence::SaveSnapshot {
        object_id: actor,
        mutation_revision: player.player.entity.mutation_revision,
        expected_version: version,
        bytes: player.encode().map_err(|e| e.to_string())?,
    };
    items.extend_from_slice(&prepared.fresh);
    freeze_inventory(InventoryFreezeInput {
        operation_id: &ticket.operation_id,
        proposal: &ticket.inventory.proposal,
        items: &items,
        other_snapshots: &[after],
        leases: &[lease],
        storage_views: &[],
        admitted_positions: &BTreeMap::new(),
    })
    .map_err(|e| e.to_string())
}

pub(super) fn receipt(
    ticket: &bace_simulation::VendorBuyReservation,
    operation: &bace_persistence::PlacementOperation,
    result: bace_persistence::OperationOutcome,
) -> Result<
    (
        bace_simulation::VendorBuyReceipt,
        Vec<bace_persistence::SaveSnapshot>,
    ),
    String,
> {
    use bace_persistence::OperationOutcome;
    let mut rows = operation.snapshots.clone();
    let count_ok = match &result {
        OperationOutcome::Committed(acks) => acks.len() == rows.len(),
        OperationOutcome::AlreadyCommitted => true,
    };
    if !count_ok || operation.operation_id != ticket.operation_id || !ticket.resident {
        return Err("resident commerce receipt identity".into());
    }
    for row in &mut rows {
        row.expected_version = row
            .expected_version
            .checked_add(1)
            .ok_or("vendor durable version")?;
        if let OperationOutcome::Committed(acks) = &result
            && !acks.iter().any(|ack| {
                ack.object_id == row.object_id
                    && ack.mutation_revision == row.mutation_revision
                    && ack.persisted_version == row.expected_version
            })
        {
            return Err("resident commerce row acknowledgement".into());
        }
    }
    Ok((
        bace_simulation::VendorBuyReceipt {
            vendor: ticket.vendor,
            marker: ticket.marker,
            operation_id: operation.operation_id.clone(),
            marker_version: ticket.marker_expected_version,
            marker_stock_revision: ticket.marker_stock_revision,
            inventory: bace_simulation::InventoryReceipt {
                operation: ticket.inventory.operation,
                revisions: ticket
                    .inventory
                    .proposal
                    .changes
                    .iter()
                    .map(|change| (change.after.id, change.after.revision))
                    .collect(),
            },
        },
        rows,
    ))
}

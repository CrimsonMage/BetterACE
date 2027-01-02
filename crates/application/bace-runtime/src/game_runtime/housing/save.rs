use super::*;
use crate::game_housing::{
    FrozenHousingPlayer, HousingFreezeInput, freeze_housing, prepare_housing_state,
};
use crate::game_inventory::{FrozenInventoryItem, InventoryFreezeInput, freeze_inventory, set};
use crate::online_player_saves::OnlinePlayerSaveService;
use bace_content::{WeenieV1, WorldRecordV1};
use bace_db_sqlite::SqliteStore;
use bace_inventory::{InventoryItem, ItemPlace};
use bace_persistence::{HouseOwnershipChange, PlacementOperation};
use bace_simulation::{HousingReceipt, InventoryReceipt};
use bace_storage_codec::{EntitySaveV1, PackGeneration, PackKey, PackLookup};

fn template(generation: &PackGeneration, class: u32) -> Result<WeenieV1, String> {
    let PackLookup::Record(row) = generation
        .lookup(PackKey {
            namespace: 1,
            id: class.into(),
        })
        .map_err(|e| e.to_string())?
    else {
        return Err("housing template missing".into());
    };
    bace_content_tools::decode(row.bytes()).map_err(|e| e.to_string())
}

pub(super) fn is_authored_slumlord(
    generation: &PackGeneration,
    id: EntityId,
) -> Result<bool, String> {
    if !(0x70000000..0x80000000).contains(&id.0) {
        return Ok(false);
    }
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 20,
            id: id.0.into(),
        })
        .map_err(|e| e.to_string())?
    else {
        return Ok(false);
    };
    let WorldRecordV1::LandblockInstance(row) =
        bace_content_tools::decode_world_record(record.bytes())?
    else {
        return Err("housing Use source kind".into());
    };
    Ok(row.is_link_child && template(generation, row.weenie_class_id)?.weenie_type == 55)
}

pub(in crate::game_runtime) async fn load_source(
    generation: Arc<PackGeneration>,
    target: EntityId,
    by_crystal: bool,
) -> Result<source::Source, String> {
    let block = ((target.0 >> 12) & 0xffff) as u16;
    tokio::task::spawn_blocking(move || {
        let region = crate::world_content::prepare(&generation, block)?;
        source::Source::from_region(&region, target, generation, by_crystal)?
            .ok_or("housing link missing or unavailable".into())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(super) async fn load(
    store: SqliteStore,
    generation: Arc<PackGeneration>,
    context: ActionContext,
    mode: Mode,
    now: i64,
    previous_purchase: i32,
    owned: Vec<FrozenInventoryItem>,
) -> Result<Prepared, String> {
    let owned_house = if let Mode::Allegiance(_, Some(monarch)) = mode {
        store
            .monarch_house(monarch.0)
            .await
            .map_err(|e| e.to_string())?
    } else if matches!(
        mode,
        Mode::Buy(..) | Mode::Query | Mode::Abandon(_) | Mode::Access(_)
    ) {
        store
            .account_house(context.account.0)
            .await
            .map_err(|e| e.to_string())?
    } else {
        None
    };
    let crystal = mode.crystal();
    let target = crystal
        .or_else(|| match mode {
            Mode::Due(house) => Some(house),
            _ => owned_house.map(EntityId),
        })
        .ok_or(access::NO_DWELLING)?;
    let (source, container) = if matches!(mode, Mode::Container(..)) {
        let (source, container) = containers::load_source(generation, target).await?;
        (source, Some(container))
    } else {
        (
            load_source(generation, target, crystal.is_some()).await?,
            None,
        )
    };
    if matches!(mode, Mode::Buy(..)) && !source.enabled {
        return Err("this dwelling is inactive".into());
    }
    let (house, version) = if let Some(row) = store
        .load(source.house.0)
        .await
        .map_err(|e| e.to_string())?
    {
        let house = HouseSaveV3::decode_migrate(&row.bytes).map_err(|e| e.to_string())?;
        if house.entity.object_id != row.object_id || house.house_id != source.house_id {
            return Err("housing snapshot source identity".into());
        }
        (house, row.persisted_version)
    } else {
        (source.initial_house(), 0)
    };
    let (owner_account, owner_name) = if let Some(owner) = house.owner_id {
        let (account, name) = store
            .housing_owner_identity(owner)
            .await
            .map_err(|e| e.to_string())?;
        (Some(account), name)
    } else {
        (None, String::new())
    };
    if matches!(mode, Mode::Access(_)) && owner_account != Some(context.account.0) {
        return Err(access::NO_DWELLING.into());
    }
    let owner_lease = if matches!(
        mode,
        Mode::Rent(..) | Mode::Access(_) | Mode::Allegiance(..)
    ) && let Some(owner) =
        house.owner_id.filter(|owner| *owner != context.actor.0)
    {
        Some(
            store
                .character_lease(owner)
                .await
                .map_err(|e| e.to_string())?
                .filter(|lease| {
                    matches!(
                        lease.state,
                        bace_persistence::OwnershipState::Offline
                            | bace_persistence::OwnershipState::Online
                    )
                })
                .ok_or("housing owner is transferring sessions")?,
        )
    } else {
        None
    };
    let account_age = if matches!(mode, Mode::Buy(..)) {
        store
            .account_creation_time(context.account)
            .await
            .map_err(|e| e.to_string())?
            .and_then(|created| now.checked_sub(created))
            .and_then(|age| u64::try_from(age).ok())
            .unwrap_or_default()
    } else {
        0
    };
    let supplement = source.rent_supplement();
    let mut state = prepare_housing_state(&house, source.interval(), Some(&supplement))
        .map_err(|e| e.to_string())?;
    state.maintenance_free = source.maintenance_free;
    let payments = payment_rows(mode.payment_ids(), &owned)?;
    let mut access = None;
    let interaction = match mode {
        Mode::Container(_, close_only, _) => {
            HousingInteraction::Container(container.ok_or("missing housing container")?, close_only)
        }
        Mode::Profile(_) => HousingInteraction::Profile,
        Mode::Query => HousingInteraction::Query,
        Mode::Allegiance(action, monarch) => {
            let (panel, interaction) = allegiance::prepare(
                action,
                monarch.ok_or(access::NO_DWELLING)?,
                source.house_type,
                &state,
            )?;
            access = Some(panel);
            interaction
        }
        Mode::Access(action) => {
            let (panel, interaction) =
                access::prepare(&store, context, &state, &source, action).await?;
            access = Some(panel);
            interaction
        }
        Mode::Abandon(offer) => {
            let deed = deed::current(&owned, context.actor, &state, offer)?;
            let mut payments = if let Some(item) = deed {
                payment_rows(&[item.0], &owned)?
            } else {
                vec![]
            };
            if let Some(offer) = offer {
                HousingInteraction::GiveDeed {
                    recipient: offer.recipient,
                    deed: payments.pop().ok_or("missing offered deed")?,
                }
            } else {
                HousingInteraction::Change(Request::Abandon, payments)
            }
        }
        Mode::Due(_) => HousingInteraction::Due { enabled: true },
        Mode::Buy(slumlord, ids) => HousingInteraction::Change(
            Request::Buy {
                slumlord,
                payments: ids.into_iter().map(EntityId).collect(),
            },
            payments,
        ),
        Mode::Rent(slumlord, ids) => HousingInteraction::Change(
            Request::Rent {
                slumlord,
                payments: ids.into_iter().map(EntityId).collect(),
            },
            payments,
        ),
    };
    let entry = HousingEntry {
        context,
        source_revision: source.generation.revision(),
        registration: HousingRegistration {
            slumlord: source.slumlord,
            state,
            rules: source.rules.clone(),
            owner_account,
        },
        interaction,
        account_age,
        previous_purchase: i64::from(previous_purchase),
        owns_house: owned_house.is_some(),
        now,
    };
    Ok(Prepared {
        contents: None,
        source,
        house,
        version,
        owner_name,
        access,
        owner_lease,
        entry,
    })
}

fn payment_rows(
    ids: &[u32],
    owned: &[FrozenInventoryItem],
) -> Result<Vec<bace_housing::PaymentItem>, String> {
    let by_id = owned
        .iter()
        .map(|row| (row.entity.object_id, row))
        .collect::<BTreeMap<_, _>>();
    let mut payments = Vec::with_capacity(ids.len());
    for id in ids {
        let row = by_id
            .get(id)
            .ok_or("housing payment is absent from accepted inventory")?;
        if !matches!(
            row.placement,
            Some(bace_storage_codec::ItemPlacementV2::Contained { equipped: 0, .. })
        ) {
            return Err("housing payment must be in the pack".into());
        }
        let state = &row.entity.state;
        let (item, _) = crate::generator_items::prepare_inventory_item(
            state,
            EntityId(*id),
            row.entity.mutation_revision,
            ItemPlace::Contained {
                container: EntityId(1),
                slot: 0,
                equipped: 0,
            },
        )?;
        payments.push(bace_housing::PaymentItem {
            item: item.id,
            template: item.template,
            revision: item.revision,
            count: item.stack,
            currency_value: item.unit_value,
            trade_note: source::int(state, 1) == 0x0004_0000,
        });
    }
    // Use matching currency before notes, then smaller denominations and stacks.
    payments.sort_by_key(|p| {
        (
            p.trade_note,
            if p.trade_note { p.currency_value } else { 0 },
            p.count,
        )
    });
    Ok(payments)
}

pub(super) fn initialize(prepared: &Prepared) -> Result<HousingOperation, String> {
    let house = &prepared.house;
    Ok(HousingOperation {
        inventory: PlacementOperation {
            operation_id: format!("house-init:{}", house.entity.object_id),
            snapshots: vec![SaveSnapshot {
                object_id: house.entity.object_id,
                mutation_revision: house.entity.mutation_revision,
                expected_version: 0,
                bytes: house.encode().map_err(|e| e.to_string())?,
            }],
            participants: vec![house.entity.object_id],
            leases: vec![],
            changes: vec![],
            storage_views: vec![],
        },
        ownership: HouseOwnershipChange {
            house: house.entity.object_id,
            house_id: house.house_id,
            expected_owner: None,
            expected_generation: 0,
            owner: None,
            generation: house.access_generation,
        },
    })
}

pub(super) struct Grants {
    pub prepared: Vec<InventoryItem>,
    pub fresh: Vec<FrozenInventoryItem>,
    pub appearance: Option<crate::player_entry::PreparedEntryAppearanceAssets>,
}

pub(super) async fn prepare_grants(
    store: SqliteStore,
    manifest: crate::region_activation::RegionAssetManifest,
    generation: Arc<PackGeneration>,
    ticket: HousingTicket,
) -> Result<Grants, String> {
    let mut stock = Vec::new();
    if ticket.proposal.reason == bace_housing::HousingReason::Purchase {
        let mut deed = template(&generation, 9549)?;
        deed::issue(&mut deed, &ticket.proposal.after)?;
        set(
            &mut deed.properties.strings,
            16,
            "Deed of ownership for your dwelling.".into(),
        );
        stock.push((deed, 1));
    }
    let mut change = ticket.proposal.currency_change;
    if change != 0 {
        let coins = template(&generation, 273)?;
        let stack = u64::try_from(source::int(&coins, 11))
            .ok()
            .filter(|n| *n > 0)
            .ok_or("Pyreal stack capacity missing")?;
        while change != 0 {
            if stock.len() >= 64 {
                return Err("housing change capacity".into());
            }
            let amount = change.min(stack);
            stock.push((
                coins.clone(),
                i32::try_from(amount).map_err(|_| "housing change range")?,
            ));
            change -= amount;
        }
    }
    if stock.is_empty() {
        return Ok(Grants {
            prepared: vec![],
            fresh: vec![],
            appearance: None,
        });
    }
    let ids = store
        .allocate_dynamic_ids(stock.len() as u16)
        .await
        .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        if ids.len() != stock.len() {
            return Err("housing grant identity count".into());
        }
        let mut prepared = Vec::with_capacity(stock.len());
        let mut fresh = Vec::with_capacity(stock.len());
        for (id, (mut state, quantity)) in ids.into_iter().zip(stock) {
            if state.weenie_id == 273 {
                set(&mut state.properties.ints, 12, quantity);
                set(&mut state.properties.ints, 19, quantity);
            }
            state
                .properties
                .instance_ids
                .retain(|property| ![1, 2, 3, 6].contains(&property.id));
            state
                .properties
                .positions
                .retain(|property| property.id != 1);
            let (item, container) = crate::generator_items::prepare_inventory_item(
                &state,
                EntityId(id),
                1,
                ItemPlace::Contained {
                    container: ticket.actor,
                    slot: 0,
                    equipped: 0,
                },
            )?;
            if container.is_some() || item.stack != quantity as u32 {
                return Err("invalid housing checkout grant".into());
            }
            prepared.push(item);
            fresh.push(FrozenInventoryItem {
                corpse: None,
                construction: None,
                source_destination: None,
                enchantments: vec![],
                entity: EntitySaveV1 {
                    object_id: id,
                    template_revision: generation.revision(),
                    mutation_revision: 0,
                    state,
                },
                placement: None,
                persisted_version: 0,
            });
        }
        let mut assets = crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
        let appearance = assets.prepare_entry_appearance(
            &fresh
                .iter()
                .map(|item| &item.entity.state)
                .collect::<Vec<_>>(),
        )?;
        Ok(Grants {
            prepared,
            fresh,
            appearance: Some(appearance),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(super) fn freeze(
    work: &Pending,
    saves: &OnlinePlayerSaveService,
    capture: &PlayerReadSnapshot,
    unix: u64,
) -> Result<HousingOperation, String> {
    let prepared = work.prepared.as_ref().ok_or("missing housing source")?;
    let (ticket, revision) = work.ticket.as_ref().ok_or("missing housing ticket")?;
    let actor = ticket.actor.0;
    let (baseline, version, lease) = saves
        .baseline(actor)
        .ok_or("missing housing player baseline")?;
    let mut player = crate::player_saves::freeze_player_operation_baseline(
        baseline,
        capture,
        PlayerSnapshotOperation::Housing(ticket.operation),
        *revision,
        unix,
    )
    .map_err(|e| e.to_string())?;
    let op_id = format!(
        "housing:{}:{}:{}",
        prepared.source.house.0, prepared.version, actor
    );
    if let Mode::Abandon(offer) = work.mode
        && (ticket.proposal.reason != bace_housing::HousingReason::Abandon
            || (offer.is_some() || !ticket.proposal.payments.is_empty())
                && work.inventory.is_none())
    {
        return Err("incomplete housing abandonment transaction".into());
    }
    let inventory = if let Some(inventory) = &work.inventory {
        let proposal = &inventory.1.proposal;
        let before = capture
            .items()
            .iter()
            .filter(|item| item.template == 273)
            .map(|item| i64::from(item.stack))
            .sum::<i64>();
        let coin = proposal
            .changes
            .iter()
            .filter(|change| change.after.template == 273)
            .try_fold(before, |total, change| {
                total.checked_add(
                    i64::from(change.after.stack)
                        - change.before.as_ref().map_or(0, |i| i64::from(i.stack)),
                )
            })
            .and_then(|coin| i32::try_from(coin).ok())
            .ok_or("housing coin value overflow")?;
        set(&mut player.player.entity.state.properties.ints, 20, coin);
        set(
            &mut player.player.entity.state.properties.ints,
            5,
            i32::try_from(proposal.actor_burden).map_err(|_| "housing burden overflow")?,
        );
        let mut leases = vec![lease];
        let mut payer_rows = Vec::new();
        if let Some(owner) = prepared.owner_lease {
            leases.push(owner);
            let mutation_revision = revision
                .checked_add(1)
                .ok_or("housing payer revision overflow")?;
            player.player.entity.mutation_revision = mutation_revision;
            payer_rows.push(SaveSnapshot {
                object_id: actor,
                mutation_revision,
                expected_version: version,
                bytes: player.encode().map_err(|e| e.to_string())?,
            });
        }
        let mut items = saves.operation_inventory_baselines(capture)?;
        if let Mode::Abandon(offer) = work.mode {
            let item = deed::current(&items, ticket.actor, &ticket.proposal.before, offer)?
                .ok_or("missing current deed at abandonment")?;
            if !matches!(&ticket.proposal.payments[..],[payment] if payment.item==item && payment.count==1)
                || !proposal
                    .changes
                    .iter()
                    .any(|c| c.after.id == item && c.after.place == ItemPlace::Removed)
            {
                return Err("housing deed retirement mismatch".into());
            }
        }
        if let Some(grants) = &work.grants {
            items.extend_from_slice(&grants.fresh);
        }
        freeze_inventory(InventoryFreezeInput {
            operation_id: &op_id,
            proposal,
            items: &items,
            other_snapshots: &payer_rows,
            leases: &leases,
            storage_views: &[],
            admitted_positions: &BTreeMap::new(),
        })
        .map_err(|e| e.to_string())?
    } else {
        let mut op = PlacementOperation {
            operation_id: op_id,
            snapshots: vec![],
            participants: vec![actor, prepared.source.house.0],
            leases: vec![lease],
            changes: vec![],
            storage_views: vec![],
        };
        // An account roommate acts under their own lease. Fence the owner's
        // identity too, but never replace their character snapshot.
        if let Some(owner) = prepared.owner_lease {
            op.leases.push(owner);
            op.participants.push(owner.character_id);
            let mutation_revision = revision
                .checked_add(1)
                .ok_or("housing actor revision overflow")?;
            player.player.entity.mutation_revision = mutation_revision;
            op.snapshots.push(SaveSnapshot {
                object_id: actor,
                mutation_revision,
                expected_version: version,
                bytes: player.encode().map_err(|e| e.to_string())?,
            });
        }
        op
    };
    freeze_housing(HousingFreezeInput {
        proposal: &ticket.proposal,
        house: &prepared.house,
        house_version: prepared.version,
        players: &[FrozenHousingPlayer {
            player,
            persisted_version: version,
        }],
        inventory,
        apartment: prepared.source.rules.apartment,
        change_prepared: work.grants.is_some(),
    })
    .map_err(|e| e.to_string())
}

pub(super) fn committed(
    op: &HousingOperation,
    outcome: &OperationOutcome,
) -> Result<Vec<SaveSnapshot>, String> {
    if let OperationOutcome::Committed(acks) = outcome
        && acks.len() != op.inventory.snapshots.len()
    {
        return Err("housing commit acknowledgement count".into());
    }
    let mut rows = op.inventory.snapshots.clone();
    for row in &mut rows {
        row.expected_version = row
            .expected_version
            .checked_add(1)
            .ok_or("housing revision overflow")?;
        if let OperationOutcome::Committed(acks) = outcome
            && !acks.iter().any(|ack| {
                ack.object_id == row.object_id
                    && ack.mutation_revision == row.mutation_revision
                    && ack.persisted_version == row.expected_version
            })
        {
            return Err("housing commit acknowledgement mismatch".into());
        }
    }
    Ok(rows)
}

pub(super) fn confirm(work: &Pending) -> Result<HousingAction, String> {
    let (ticket, revision) = work
        .ticket
        .as_ref()
        .ok_or("housing commit missing ticket")?;
    let state = &ticket.proposal.after;
    let household = HousingReceipt {
        operation: ticket.operation,
        house: state.house,
        revision: state.revision,
        generation: state.generation,
        owner: state.owner,
    };
    let inventory = work.inventory.as_ref().map(|pair| {
        (
            pair.0.clone(),
            InventoryReceipt {
                operation: pair.1.operation,
                revisions: pair
                    .1
                    .proposal
                    .changes
                    .iter()
                    .map(|change| (change.after.id, change.after.revision))
                    .collect(),
            },
        )
    });
    let boot = if ticket.proposal.revoked_entry() {
        let source = &work.prepared.as_ref().ok_or("missing house source")?.source;
        Some(bace_simulation::HousingBootSite {
            issuer: work.context,
            home: access::position(source.position),
            destination: source.boot.map(access::position),
        })
    } else {
        None
    };
    Ok(HousingAction::Confirm {
        boot,
        actor_revision: *revision,
        household,
        inventory,
    })
}

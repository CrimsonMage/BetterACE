//! Pinned ACE Player_Location resolves an account house for /hr, but only
//! the monarch's character house for /hom. Both land at the linked Slumlord.
use super::*;
use bace_simulation::{PreparedDwellingRecall, PreparedRecallHouse};
use bace_storage_codec::{HouseSaveV3, PackGeneration};
use bace_types::EntityId;

pub(super) async fn lookup(
    store: bace_db_sqlite::SqliteStore,
    generation: Arc<PackGeneration>,
    context: ActionContext,
    kind: RecallKind,
    monarch: Option<EntityId>,
) -> Result<Option<PreparedDwellingRecall>, String> {
    let target = match (kind, monarch) {
        (RecallKind::House, _) => store.account_house(context.account.0).await,
        (RecallKind::AllegianceHousing, Some(id)) => store.monarch_house(id.0).await,
        _ => return Ok(None),
    }
    .map_err(|e| e.to_string())?;
    let Some(target) = target else {
        return Ok(None);
    };
    let source =
        crate::game_runtime::housing::load_source(generation, EntityId(target), false).await?;
    let row = store
        .load(target)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("missing dwelling snapshot")?;
    let house = HouseSaveV3::decode_migrate(&row.bytes).map_err(|e| e.to_string())?;
    if house.entity.object_id != target || house.house_id != source.house_id {
        return Err("dwelling recall identity mismatch".into());
    }
    let Some(owner) = house.owner_id else {
        return Ok(None);
    };
    let (owner_account, _) = store
        .housing_owner_identity(owner)
        .await
        .map_err(|e| e.to_string())?;
    let pos = source.slumlord_position;
    let destination = bace_interactions::PortalPosition {
        cell: pos.cell,
        origin: pos.origin,
        rotation: pos.rotation,
    };
    destination
        .validate()
        .map_err(|e| format!("invalid slumlord position: {e:?}"))?;
    let allegiance_monarch = house
        .entity
        .state
        .properties
        .instance_ids
        .iter()
        .find(|p| {
            p.id == 26
                && house
                    .access
                    .iter()
                    .any(|a| a.player_id == p.value && a.permissions & 1 != 0)
        })
        .map(|p| EntityId(p.value));
    Ok(Some(PreparedDwellingRecall {
        anchor: PreparedRecallHouse {
            house: source.house,
            slumlord: source.slumlord,
            house_type: source.house_type as u32,
            destination,
        },
        owner: EntityId(owner),
        owner_account,
        access_generation: house.access_generation,
        allegiance_monarch,
    }))
}

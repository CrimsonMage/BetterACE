//! The same public API scenarios also run against the native player backend.
use bace_db_sqlite::{SqliteStore, StoreError};
#[path = "sqlite/fixture.rs"]
mod fixture;
type Cluster = fixture::Fixture<true>;
use bace_persistence::SaveSnapshot;
fn snapshot(id: u32, expected_version: i64, bytes: &[u8]) -> SaveSnapshot {
    SaveSnapshot {
        object_id: id,
        mutation_revision: 55,
        expected_version,
        bytes: bytes.to_vec(),
    }
}
#[path = "sqlite/allegiance.rs"]
mod allegiance;
#[path = "sqlite/constructed_promotion.rs"]
mod constructed_promotion;
#[path = "sqlite/enchantments.rs"]
mod enchantments;
#[path = "sqlite/gameplay.rs"]
mod gameplay;
#[path = "sqlite/identity.rs"]
mod identity;
#[path = "sqlite/item_construction.rs"]
mod item_construction;
#[path = "sqlite/item_source_origin.rs"]
mod item_source_origin;
#[path = "sqlite/no_corpse_forest.rs"]
mod no_corpse_forest;
#[path = "sqlite/placements.rs"]
mod placements;
#[path = "sqlite/staff_gags.rs"]
mod staff_gags;
#[path = "sqlite/vendor_default_buy.rs"]
mod vendor_default_buy;
#[path = "sqlite/vendor_stock.rs"]
mod vendor_stock;

#[path = "sqlite/account_admin.rs"]
mod account_admin;

#[path = "sqlite/account_bans.rs"]
mod account_bans;

#[path = "sqlite/npc_stage.rs"]
mod npc_stage;

#[path = "sqlite/login_instances.rs"]
mod login_instances;

#[path = "sqlite/owned_saves.rs"]
mod owned_saves;

#[path = "sqlite/projectile_aliases.rs"]
mod projectile_aliases;

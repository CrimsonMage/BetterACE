//! Select melee fixture seats from the accepted authored Academy placements.
use bace_content::{LandblockInstanceRowV1, Position, WeenieV1};
use bace_geometry::Vec3;
use bace_physics::{CollisionShape, GeometryRegion};
use bace_storage_codec::PackGeneration;
use bace_types::EntityId;
use std::collections::BTreeSet;

use crate::region_activation::{RegionAssetManifest, VerifiedRegionAssets};

const SPARRING_GOLEM: u32 = 12698;
// The accepted ACE v0.9.295 source has authored generator children with this
// WCID in these blocks. Verify both the links and positions in the accepted pack.
const ACADEMY_COMBAT_LANDBLOCKS: [u16; 26] = [
    0x0363, 0x0364, 0x0365, 0x0366, 0x0367, 0x0368, 0x7202, 0x7203, 0x7204, 0x7302, 0x7303, 0x7f03,
    0x7f04, 0x8002, 0x8003, 0x8004, 0x8602, 0x8603, 0x8604, 0x8702, 0x8703, 0x8c04, 0x8d02, 0x8d03,
    0x8d04, 0x8e02,
];

#[derive(Clone, Copy)]
pub(in crate::game_runtime::tests::entered) struct Encounter {
    pub(in crate::game_runtime::tests::entered) authored: EntityId,
    pub(in crate::game_runtime::tests::entered) cell: u32,
    pub(in crate::game_runtime::tests::entered) origin: [f32; 3],
}

struct EncounterSeats {
    encounter: Encounter,
    positions: Vec<Position>,
}

pub(in crate::game_runtime::tests::entered) struct CombatLayout {
    encounters: Vec<EncounterSeats>,
}

impl CombatLayout {
    pub(in crate::game_runtime::tests::entered) fn prepare(
        manifest: &RegionAssetManifest,
        generation: &PackGeneration,
        avatar: &WeenieV1,
    ) -> Result<Self, String> {
        let shape = player_shape(manifest, avatar)?;
        let mut assets = VerifiedRegionAssets::open(manifest)?;
        let mut by_block = Vec::new();
        for landblock in ACADEMY_COMBAT_LANDBLOCKS {
            let content = crate::world_content::prepare(generation, landblock)?;
            let geometry = match assets.prepare_geometry(landblock) {
                Ok(geometry) => geometry,
                Err(reason) => {
                    eprintln!(
                        "mixed_load native_combat_layout skipped_unsafe_landblock={landblock:04x} reason={reason:?}"
                    );
                    continue;
                }
            };
            let mut encounters = Vec::new();
            let linked: BTreeSet<_> = content
                .instances
                .iter()
                .flat_map(|parent| parent.links.iter().map(|link| link.child_guid))
                .collect();
            for entry in content.instances.iter().filter(|entry| {
                entry.source.weenie_class_id == SPARRING_GOLEM
                    && (!entry.source.is_link_child || linked.contains(&entry.source.guid))
            }) {
                let positions = seat_positions(&geometry, &shape, &entry.source);
                if !positions.is_empty() {
                    let source = &entry.source;
                    encounters.push(EncounterSeats {
                        encounter: Encounter {
                            authored: EntityId(source.guid),
                            cell: source.obj_cell_id,
                            origin: [source.origin_x, source.origin_y, source.origin_z],
                        },
                        positions,
                    });
                }
            }
            if !encounters.is_empty() {
                by_block.push(encounters.into_iter());
            }
        }
        let blocks = by_block.len();
        let mut encounters = Vec::new();
        while !by_block.is_empty() {
            encounters.extend(by_block.iter_mut().filter_map(Iterator::next));
            by_block.retain(|block| block.len() != 0);
        }
        eprintln!(
            "mixed_load native_combat_layout blocks={blocks} targets={} seats={}",
            encounters.len(),
            encounters
                .iter()
                .map(|target| target.positions.len())
                .sum::<usize>()
        );
        Ok(Self { encounters })
    }

    /// Keep each group around a single checked spawn. Fill halls in order
    /// for the concentrated combat workload, with four separate positions.
    pub(in crate::game_runtime::tests::entered) fn group_seats(
        &self,
    ) -> Vec<(Position, Encounter)> {
        let mut targets: Vec<_> = self
            .encounters
            .iter()
            .filter(|target| target.positions.len() >= 4)
            .collect();
        targets.sort_by_key(|target| target.encounter.cell >> 16);
        targets
            .into_iter()
            .flat_map(|target| {
                target
                    .positions
                    .iter()
                    .take(4)
                    .cloned()
                    .map(|position| (position, target.encounter))
            })
            .collect()
    }

    pub(in crate::game_runtime::tests::entered) fn seat(
        &self,
        ordinal: usize,
    ) -> Option<(Position, Encounter)> {
        let encounter_count = self.encounters.len();
        let encounter = self.encounters.get(ordinal.checked_rem(encounter_count)?)?;
        let position = encounter.positions.get(ordinal / encounter_count)?.clone();
        Some((position, encounter.encounter))
    }
}

fn player_shape(
    manifest: &RegionAssetManifest,
    avatar: &WeenieV1,
) -> Result<std::sync::Arc<CollisionShape>, String> {
    let setup = avatar
        .properties
        .data_ids
        .iter()
        .find(|p| p.id == 1)
        .ok_or("synthetic avatar has no setup")?
        .value;
    let scale = avatar
        .properties
        .floats
        .iter()
        .find(|p| p.id == 39)
        .map_or(1.0, |scale| scale.value as f32);
    let bytes = manifest
        .portal_archive()?
        .read(setup)
        .map_err(|error| error.to_string())?;
    let setup = bace_dat::CollisionSetup::decode(&bytes).map_err(|error| error.to_string())?;
    crate::world_admission::prepare_collision_shape(&setup, scale)
}

fn seat_positions(
    geometry: &GeometryRegion,
    shape: &CollisionShape,
    golem: &LandblockInstanceRowV1,
) -> Vec<Position> {
    let target = Vec3::new(golem.origin_x, golem.origin_y, golem.origin_z);
    let eye = Vec3::new(0.0, 0.0, 0.7);
    [
        (1.28_f32, 0.0_f32),
        (0.0, 1.28),
        (-1.28, 0.0),
        (0.0, -1.28),
        (0.91, 0.91),
        (-0.91, 0.91),
        (-0.91, -0.91),
        (0.91, -0.91),
    ]
    .into_iter()
    .filter_map(|(x, y)| {
        let origin = target + Vec3::new(x, y, 0.0);
        geometry
            .validate_placement(golem.obj_cell_id, origin, shape, &[], 0)
            .ok()?;
        if !geometry
            .segment_clear(golem.obj_cell_id, origin + eye, target + eye, None)
            .ok()?
        {
            return None;
        }
        let (sine, cosine) = (x.atan2(-y) * 0.5).sin_cos();
        Some(Position {
            obj_cell_id: golem.obj_cell_id,
            position_x: origin.x,
            position_y: origin.y,
            position_z: origin.z,
            rotation_w: cosine,
            rotation_x: 0.0,
            rotation_y: 0.0,
            rotation_z: sine,
        })
    })
    .collect()
}

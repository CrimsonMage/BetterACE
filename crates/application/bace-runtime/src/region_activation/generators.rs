//! Cold source-root adaptation. Failed geometry/profile prerequisites remain
//! explicit held roots; the valid immutable batch is admitted by one owner command.
use super::*;
use bace_gameplay_api::{GeneratorIdentity, GeneratorLink, GeneratorLocation};
use bace_geometry::Vec3;
use bace_physics::GeometryError;
use bace_simulation::{PreparedGeneratorRegion, PreparedGeneratorRoot};
use bace_types::EntityId;
use sha2::{Digest, Sha256};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RootSource {
    Instance,
    Encounter,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Settlement {
    Fixed,
    Shallow,
    TerrainGenerator,
}

pub struct PreparedGeneratorActivation {
    pub admission: PreparedGeneratorRegion,
    pub held: Vec<(u32, String)>,
}
impl PreparedRegionActivation {
    /// Linked child rows can carry the landblock header as an outdoor cell
    /// hint, just like standalone source roots. Resolve it with the prepared
    /// target's primary collision sphere before installing the definition.
    pub(crate) fn normalized_generator_links(
        &self,
        parent: u32,
    ) -> Result<Vec<GeneratorLink>, String> {
        let mut links =
            crate::generator_preparation::region_generator_links(&self.content, parent)?;
        for link in &mut links {
            if link.location.cell & 0xffff != 0 {
                continue;
            }
            let physical = self
                .physical
                .get(&link.weenie_class_id)
                .ok_or("linked child physical template absent")?
                .as_ref()
                .map_err(Clone::clone)?;
            // Linked children enter through PlacementSearch as mobile bodies.
            let q = link.location.rotation;
            let heading = (2. * q[2].atan2(q[3])).rem_euclid(std::f32::consts::TAU);
            let center = physical
                .shape
                .spheres_at(heading)
                .next()
                .ok_or("linked child collision shape has no primary sphere")?
                .center;
            let position = bace_geometry::Vec3::new(
                link.location.origin[0],
                link.location.origin[1],
                link.location.origin[2],
            ) + center;
            let (cell, _) =
                crate::region_geometry::normalize_outdoor(link.location.cell | 0xffff, position)?;
            if cell >> 16 != link.location.cell >> 16 || self.geometry.cell(cell).is_none() {
                return Err("linked child outdoor cell is outside prepared region".into());
            }
            link.location.cell = cell;
        }
        Ok(links)
    }
    /// Encounter IDs are allocated durably before preparation; row IDs are not
    /// object GUIDs. Retry supplies the same map and activation fence.
    pub fn prepare_generator_admission(
        &self,
        encounter_ids: &BTreeMap<u32, EntityId>,
        options: crate::generator_preparation::GeneratorPreparationOptions,
    ) -> Result<PreparedGeneratorActivation, String> {
        self.prepare_generator_admission_with_loadouts(encounter_ids, options, &BTreeMap::new())
    }
    pub fn prepare_generator_admission_with_loadouts(
        &self,
        encounter_ids: &BTreeMap<u32, EntityId>,
        options: crate::generator_preparation::GeneratorPreparationOptions,
        loadouts: &BTreeMap<EntityId, bace_simulation::PreparedNpcLoadout>,
    ) -> Result<PreparedGeneratorActivation, String> {
        let revision = self.fence.content_generation;
        let epoch = self.fence.activation_epoch;
        if revision == 0
            || epoch == 0
            || self.content.landblock != self.fence.landblock
            || self.content.content_generation != revision
        {
            return Err("region admission fence mismatch".into());
        }
        let mut admission = PreparedGeneratorRegion {
            landblock: self.fence.landblock,
            epoch,
            revision,
            geometry: self.geometry.clone(),
            roots: vec![],
            containers: vec![],
            definitions: vec![],
            templates: vec![],
            creatures: vec![],
        };
        let mut held = Vec::new();
        for (&id, template) in &self.content.templates {
            if !template.properties.generators.is_empty() || template.weenie_type == 12 {
                let definition = crate::generator_preparation::prepare_generator(
                    template,
                    identity(EntityId(id), 1, revision),
                    GeneratorLocation {
                        cell: 0x00010001,
                        origin: [0.0; 3],
                        rotation: [0.0, 0.0, 0.0, 1.0],
                    },
                    &[],
                    options,
                )?;
                admission.templates.push((id, definition));
            }
        }
        for (&id, creature) in &self.creatures {
            // The content closure also includes future generator targets.
            // A failed target remains unavailable; its spawn will report
            // the preparation error, while placed roots are checked below.
            if let Ok(c) = creature {
                admission.creatures.push((id, c.clone()));
            }
        }
        for instance in self.content.instances.iter().filter(|i| {
            !i.source.is_link_child
                || self.door_switches.contains_key(&EntityId(i.source.guid))
                || i.template.weenie_type == 55
                    && self.content.instances.iter().any(|parent| {
                        parent.template.weenie_type == 53
                            && parent
                                .links
                                .iter()
                                .any(|link| link.child_guid == i.source.guid)
                    })
        }) {
            let source = &instance.source;
            let location = GeneratorLocation {
                cell: source.obj_cell_id,
                origin: [source.origin_x, source.origin_y, source.origin_z],
                rotation: [
                    source.angles_x,
                    source.angles_y,
                    source.angles_z,
                    source.angles_w,
                ],
            };
            let links = self.normalized_generator_links(source.guid)?;
            let owner = self
                .npc_recovery
                .get(&EntityId(source.guid))
                .map_or(self, |pin| pin.prepared.as_ref());
            if let Err(error) = owner.prepare_root(
                &mut admission,
                &instance.template,
                RootSource::Instance,
                EntityId(source.guid),
                location,
                &links,
                options,
                loadouts.get(&EntityId(source.guid)),
            ) {
                held.push((source.guid, error));
            }
        }
        let mut ids = BTreeSet::new();
        for encounter in &self.content.encounters {
            let source = &encounter.source;
            let Some(&entity) = encounter_ids.get(&source.id) else {
                held.push((source.id, "encounter GUID not allocated".into()));
                continue;
            };
            if !(0x80000000..=0xfffffffe).contains(&entity.0) || !ids.insert(entity) {
                return Err("invalid or duplicate encounter GUID".into());
            }
            let position = crate::region_geometry::encounter_position(
                &self.geometry,
                self.fence.landblock,
                source.cell_x,
                source.cell_y,
            );
            match position {
                Ok((cell, p)) => {
                    if let Err(error) = self.prepare_root(
                        &mut admission,
                        &encounter.template,
                        RootSource::Encounter,
                        entity,
                        GeneratorLocation {
                            cell,
                            origin: [p.x, p.y, p.z],
                            rotation: [0.0, 0.0, 0.0, 1.0],
                        },
                        &[],
                        options,
                        loadouts.get(&entity),
                    ) {
                        held.push((source.id, error));
                    }
                }
                Err(error) => held.push((source.id, error)),
            }
        }
        Ok(PreparedGeneratorActivation { admission, held })
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "cold source root joins authored placement, regional links and optional reserved loadout"
    )]
    fn prepare_root(
        &self,
        batch: &mut PreparedGeneratorRegion,
        template: &bace_content::WeenieV1,
        source: RootSource,
        entity: EntityId,
        location: GeneratorLocation,
        links: &[bace_gameplay_api::GeneratorLink],
        options: crate::generator_preparation::GeneratorPreparationOptions,
        loadout: Option<&bace_simulation::PreparedNpcLoadout>,
    ) -> Result<(), String> {
        let creature = if crate::generator_preparation::is_creature_template(template.weenie_type) {
            Some(
                self.creatures
                    .get(&template.weenie_id)
                    .ok_or("static creature template absent")?
                    .as_ref()
                    .map_err(|error| format!("creature {}: {error}", template.weenie_id))?
                    .clone(),
            )
        } else {
            None
        };
        if creature.as_ref().is_some_and(|c| c.requires_equipment) && loadout.is_none() {
            return Err("creature equipment GUIDs/loadout not prepared".into());
        }
        let physical = self
            .physical
            .get(&template.weenie_id)
            .ok_or("root physical template not prepared")?
            .as_ref()
            .map_err(Clone::clone)?;
        let q = location.rotation;
        if q[0].abs() > 0.0002
            || q[1].abs() > 0.0002
            || !(0.999..=1.001).contains(&q.iter().map(|v| v * v).sum::<f32>())
        {
            return Err("unsupported root collision orientation".into());
        }
        // Match generator_region's Body placement mode. Keep the shared
        // template in local space for later movement and other instances.
        let heading = if creature.is_some() {
            (2. * q[2].atan2(q[3])).rem_euclid(std::f32::consts::TAU)
        } else {
            0.
        };
        let placement = physical.shape.oriented(heading);
        let mut location = location;
        if location.cell & 0xffff == 0 {
            // Complete-world rows can use the landblock header as an outdoor
            // cell hint. Resolve it from the source primary collision sphere;
            // actual shape/terrain admission still follows below.
            let center = placement
                .spheres()
                .first()
                .ok_or("root collision shape has no primary sphere")?
                .center;
            let position = bace_geometry::Vec3::new(
                location.origin[0],
                location.origin[1],
                location.origin[2],
            ) + center;
            let (cell, _) =
                crate::region_geometry::normalize_outdoor(location.cell | 0xffff, position)?;
            if cell >> 16 != location.cell >> 16 {
                return Err("outdoor root crosses region boundary".into());
            }
            location.cell = cell;
        }
        let visible: Vec<_> = self
            .visibility
            .iter()
            .find(|row| row.cell.0 == location.cell)
            .map(|row| row.visible_cells.iter().map(|cell| cell.0).collect())
            .unwrap_or_default();
        location.cell = self
            .geometry
            .placement_cell(
                location.cell,
                bace_geometry::Vec3::new(
                    location.origin[0],
                    location.origin[1],
                    location.origin[2],
                ),
                &placement,
                &visible,
            )
            .map_err(|error| format!("root {:#x} cell {:#x}: {error}", entity.0, location.cell))?;
        let position = Vec3::new(location.origin[0], location.origin[1], location.origin[2]);
        let authored_static = template.weenie_type == 7;
        if authored_static {
            self.geometry.validate_authored_static_placement(
                location.cell,
                position,
                &physical.shape,
            )
        } else {
            // A procedural encounter starts at sampled ground height. Its
            // collision sphere can penetrate a slope even at that exact Z.
            // Preserve fixed instance coordinates for authored generators.
            let terrain_generator =
                source == RootSource::Encounter && !template.properties.generators.is_empty();
            let outdoor = (1..=64).contains(&(location.cell & 0xffff));
            let settlement = if template.weenie_type == 19 || (outdoor && creature.is_some()) {
                Settlement::Shallow
            } else if outdoor && terrain_generator {
                Settlement::TerrainGenerator
            } else {
                Settlement::Fixed
            };
            checked_root_position(
                &self.geometry,
                location.cell,
                position,
                &placement,
                entity,
                settlement,
            )
            .map(|accepted| location.origin[2] = accepted.z)
        }
        .map_err(|error| format!("root {:#x} cell {:#x}: {error}", entity.0, location.cell))?;
        let portal = authored_static
            .then(|| {
                crate::portal_preparation::prepare_portal_anchor(
                    entity.0,
                    template,
                    bace_interactions::PortalPosition {
                        cell: location.cell,
                        origin: location.origin,
                        rotation: [q[3], q[0], q[1], q[2]],
                    },
                )
                .map(Arc::new)
                .map_err(|error| format!("authored portal template: {error:?}"))
            })
            .transpose()?;
        let definition = if template.properties.generators.is_empty() && template.weenie_type != 12
        {
            None
        } else {
            Some(crate::generator_preparation::prepare_generator(
                template,
                identity(entity, batch.epoch, batch.revision),
                location,
                links,
                options,
            )?)
        };
        let int = |id| {
            template
                .properties
                .ints
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
        };
        // ACE PhysicsObj.FindObjCollisions and FindObjCollisions_Inner.
        // The stationary body remains usable and visible. Doors use the live
        // motion hook for solidity, and a mobile creature must never be pinned.
        let authored_ethereal = creature.is_none() && physical.shape.is_ethereal();
        let container = if crate::generator_preparation::is_container_template(template.weenie_type)
            && loadout.is_none()
        {
            let slots = |property, fallback| {
                if matches!(template.weenie_type, 20 | 21) {
                    crate::generator_items::item_capacity(
                        template.weenie_type,
                        int(property),
                        fallback,
                    )
                } else {
                    match int(property) {
                        Some(-1) | None => Ok(0),
                        Some(value) => {
                            u32::try_from(value).map_err(|_| "negative root capacity".to_owned())
                        }
                    }
                }
            };
            Some(bace_inventory::InventoryContainer {
                id: entity,
                revision: 1,
                root_owner: None,
                slots: slots(6, 120)?,
                pack_slots: slots(7, 10)?,
                burden_limit: u64::try_from(int(96).unwrap_or(i32::MAX))
                    .map_err(|_| "negative burden limit")?,
                accessible: true,
                open: false,
                generation: batch.epoch,
            })
        } else {
            None
        };
        // Pinned ACE Chest.SetEphemeralValues starts closed. Keep only the
        // lock of a physically placed chest, never a future generator child.
        let chest = if template.weenie_type == 20 {
            let properties = &template.properties;
            let use_radius = properties
                .floats
                .iter()
                .find(|p| p.id == 54)
                .map_or(0., |p| p.value as f32);
            let code = properties
                .strings
                .iter()
                .find(|p| p.id == 12)
                .map(|p| p.value.as_str());
            if !(0.0..=192.0).contains(&use_radius)
                || code.is_some_and(|s| s.len() > 256 || s.contains('\0'))
            {
                return Err("unsupported chest lock data".into());
            }
            // ACE Chest.ChestResetInterval clamps intervals below 15 seconds to 120.
            let interval = properties
                .floats
                .iter()
                .find(|p| p.id == 11)
                .map_or(120., |p| p.value);
            if !interval.is_finite() {
                return Err("invalid chest reset interval".into());
            }
            Some(bace_simulation::PreparedChest {
                reset_ticks: if interval < 15. {
                    3600
                } else {
                    (interval * 30.).ceil() as u64
                },
                regen_on_close: properties.bools.iter().any(|p| p.id == 86 && p.value),
                quest: properties
                    .strings
                    .iter()
                    .find(|p| p.id == 33)
                    .map(|p| Arc::from(p.value.as_str())),
                quest_emotes: properties
                    .emotes
                    .iter()
                    .any(|e| matches!(e.category, 12 | 13)),
                has_motion: properties
                    .data_ids
                    .iter()
                    .any(|p| p.id == 2 && p.value != 0),
                locked: properties.bools.iter().any(|p| p.id == 3 && p.value),
                code: code.map(Arc::from),
                use_radius,
            })
        } else {
            None
        };
        batch.roots.push(PreparedGeneratorRoot {
            chest,
            script: None,
            entity,
            location,
            shape: physical.shape.clone(),
            authored_static,
            authored_ethereal,
            portal,
            creature,
            loadout: loadout.cloned(),
        });
        if let Some(container) = container {
            batch.containers.push(container);
        }
        if let Some(definition) = definition {
            batch.definitions.push(definition);
        }
        Ok(())
    }
}

/// ACE PhysicsObj.enter_world and GDLE CPhysicsObj::enter_world both try
/// placement with sliding. Cold roots only recover floor contacts
/// straight up in their resolved cell, using their unchanged collision shape.
fn checked_root_position(
    geometry: &GeometryRegion,
    cell: u32,
    position: Vec3,
    shape: &CollisionShape,
    entity: EntityId,
    settlement: Settlement,
) -> Result<Vec3, GeometryError> {
    let validate = |candidate| geometry.validate_placement(cell, candidate, shape, &[], entity.0);
    match validate(position) {
        Ok(()) => return Ok(position),
        Err(GeometryError::Invalid) if settlement != Settlement::Fixed => {}
        Err(error) => return Err(error),
    }
    // On cliffs the generator's fallback sphere can overlap both triangles
    // at a seam. A single ground normal cannot determine its clearance.
    // Only extend the 100 mm search to 500 mm for an ethereal encounter
    // sampled on bare terrain. Never lift through scenery or from below ground.
    let steps = if settlement == Settlement::TerrainGenerator
        && shape.is_ethereal()
        && geometry.cell(cell).is_some_and(|c| {
            c.terrain
                && c.restriction.is_none()
                && c.faces.len() == 2
                && c.faces.iter().all(|face| face.object.is_none())
                && c.solids.is_empty()
                && c.static_primitives.is_empty()
        })
        && !geometry.has_building(cell)?
        && geometry.ground_at(cell, position)?.0 == position.z
    {
        100
    } else {
        20
    };
    for step in 1_u16..=steps {
        let candidate = position + Vec3::new(0.0, 0.0, f32::from(step) * 0.005);
        match validate(candidate) {
            Ok(()) => return Ok(candidate),
            Err(GeometryError::Invalid) => {}
            Err(error) => return Err(error),
        }
    }
    Err(GeometryError::Invalid)
}

pub(crate) fn identity(entity: EntityId, epoch: u64, revision: u64) -> GeneratorIdentity {
    let mut h = Sha256::new();
    h.update(b"BetterACE generator activation v1");
    h.update(entity.0.to_le_bytes());
    h.update(epoch.to_le_bytes());
    h.update(revision.to_le_bytes());
    let bytes = h.finalize();
    let mut random_identity = [0; 16];
    random_identity.copy_from_slice(&bytes[..16]);
    GeneratorIdentity {
        entity,
        incarnation: epoch,
        content_revision: revision,
        random_identity,
    }
}

//! Pinned ACE 47edade3 DeveloperCommands.HandleDist (1553–1571) and
//! HandleFellowDist (2690–2714). Only accepted simulation poses are read.
use super::*;
use crate::kernel::staff_rewards::grouped;
use bace_emotes::SignalCylinder;
use bace_fellowship::FellowRewardMember;

impl Kernel {
    pub(super) fn staff_appraisal_distances(
        &self,
        actor: EntityId,
    ) -> Result<Vec<String>, StaffError> {
        // CommandHandlerHelper.GetLastAppraisedObject reads the requested
        // appraisal even on failure. Health and mana queries do not select it.
        let selection = self
            .staff
            .selections
            .get(&actor)
            .ok_or(StaffError::NotBound)?;
        let Some(target) = selection.requested_appraisal else {
            return Ok(vec![
                "GetLastAppraisedObject() - no appraisal target".into(),
            ]);
        };
        use bace_gameplay_api::selection::AppraisedObject;
        // CommandHandlerHelper.GetLastAppraisedObject resolves the target
        // again. A missing item or an unloaded region invalidates the stamp.
        let valid = match selection.requested_object {
            Some(stamp @ AppraisedObject::Carried { owner, .. }) => {
                if self.carried_appraisal(actor, target, owner) == Some(stamp) {
                    // HandleDist:1556 requires independent physics. Container.cs:558
                    // clears Location, and Landblock.cs:978–981 destroys pickup
                    // physics. Never use a prior world pose or the owner's pose.
                    return Ok(Vec::new());
                }
                false
            }
            Some(stamp @ AppraisedObject::Static { block, .. }) => {
                self.static_appraisal(actor, target) == Some(stamp)
                    && self
                        .region_unloads
                        .roots
                        .get(&block)
                        .is_some_and(|roots| roots.contains(&target))
            }
            None => {
                self.target_in_landblock_scope(actor, target) == Ok(true)
                    && !self.world.is_in_portal_transit(target)
                    && self
                        .world
                        .combatant(target)
                        .is_some_and(|c| Some(c.body_guid()) == selection.requested_body)
            }
        };
        if !valid {
            return Ok(vec![format!(
                "GetLastAppraisedObject() - couldn't find {:08X}",
                target.0
            )]);
        }
        let (source_cell, from) = self.staff_cylinder(actor)?;
        let (target_cell, to) = self.staff_cylinder(target)?;
        distance_lines(source_cell, from, target_cell, to)
    }

    fn staff_cylinder(&self, actor: EntityId) -> Result<(CellId, SignalCylinder), StaffError> {
        let (cell, state) = self
            .world
            .actor_state(actor)
            .map_err(|_| StaffError::MissingTarget)?;
        let body = self
            .world
            .body(actor)
            .map_err(|_| StaffError::MissingTarget)?;
        let (radius, height) = if let Some(shape) = body.collision_shape() {
            (
                shape.nominal_radius().ok_or(StaffError::MissingGeometry)?,
                shape.nominal_height().ok_or(StaffError::MissingGeometry)?,
            )
        } else {
            (body.collision_radius(), 2. * body.collision_radius())
        };
        Ok((
            cell,
            SignalCylinder {
                position: state.position(),
                radius,
                height,
            },
        ))
    }

    pub(super) fn staff_fellowship_distances(
        &self,
        actor: EntityId,
    ) -> Result<Vec<String>, StaffError> {
        let Some(members) = self.fellowship_members(actor) else {
            return Ok(vec![
                "You must be in a fellowship to use this command.".into(),
            ]);
        };
        let (cell, state) = self
            .world
            .actor_state(actor)
            .map_err(|_| StaffError::MissingTarget)?;
        let source = member(actor, cell, 0.);
        let mut lines = Vec::with_capacity(members.len());
        for &id in members {
            let presence = self
                .social
                .directory
                .presence(id)
                .ok_or(StaffError::MissingTarget)?;
            let (other_cell, other) = self
                .world
                .actor_state(id)
                .map_err(|_| StaffError::MissingTarget)?;
            // ACE.Entity.Position.Distance2D / DistanceTo apply the block
            // delta before local subtraction, unlike PositionExtensions.ToGlobal.
            let delta = other
                .position()
                .retail_offset_to(other_cell.0, cell.0, state.position());
            lines.push(fellow_line(
                &presence.identity.name,
                source,
                id,
                other_cell,
                delta,
            )?);
        }
        Ok(lines)
    }
}

fn block(cell: CellId) -> Vec3 {
    Vec3::new(
        (cell.0 >> 24) as f32 * 192.,
        ((cell.0 >> 16) & 255) as f32 * 192.,
        0.,
    )
}

fn planar(delta: Vec3) -> f32 {
    (delta.x * delta.x + delta.y * delta.y).sqrt()
}

fn distance_lines(
    source: CellId,
    from: SignalCylinder,
    target: CellId,
    mut to: SignalCylinder,
) -> Result<Vec<String>, StaffError> {
    let delta = (block(source) + from.position) - (block(target) + to.position);
    // Physics.Common.Position.GetOffset applies LandDefs.GetBlockOffset
    // before subtraction. CylinderDistance keeps its signed vertical correction.
    to.position = (block(target) - block(source)) + to.position;
    let cylinder = bace_emotes::cylinder_distance(from, to).map_err(|_| StaffError::Invalid)?;
    Ok(vec![
        format!("Dist: {}", delta.length_squared().sqrt()),
        format!("2D Dist: {}", planar(delta)),
        format!("CylDist: {cylinder}"),
    ])
}

fn member(actor: EntityId, cell: CellId, distance_2d: f32) -> FellowRewardMember {
    FellowRewardMember {
        actor,
        // The distance scalar needs no XP table or level.
        level: 0,
        xp_to_next_level: 0,
        indoor: cell.0 & 0xffff >= 0x100,
        landblock: (cell.0 >> 16) as u16,
        distance_2d,
    }
}

fn fellow_line(
    name: &str,
    source: FellowRewardMember,
    actor: EntityId,
    cell: CellId,
    delta: Vec3,
) -> Result<String, StaffError> {
    let fellow = member(actor, cell, planar(delta));
    let scalar = bace_fellowship::distance_scalar(&source, &fellow, false)
        .map_err(|_| StaffError::Invalid)?;
    // ACE N0 uses nearest-even integer rounding with thousands separators.
    Ok(format!(
        "{name} | 2d: {} | 3d: {} | Scalar: {scalar:.0}",
        grouped(fellow.distance_2d.round_ties_even() as u64),
        grouped(delta.length_squared().sqrt().round_ties_even() as u64)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_global_offsets_and_signed_cylinder_correction() {
        // PositionExtensions.ToGlobal and Physics.Common.Position.CylinderDistance.
        // dx=3 and dz=4 give length 5. Reach=4 and vertical gap=3 give 5.
        let from = SignalCylinder {
            position: Vec3::new(190., 1., 0.),
            radius: 0.5,
            height: 1.,
        };
        let to = SignalCylinder {
            position: Vec3::new(1., 1., 4.),
            ..from
        };
        let cell = CellId(0x12340001);
        assert_eq!(
            distance_lines(cell, from, CellId(0x13340001), to).unwrap(),
            ["Dist: 5", "2D Dist: 3", "CylDist: 5"]
        );
        assert_eq!(
            distance_lines(cell, from, cell, from).unwrap(),
            ["Dist: 0", "2D Dist: 0", "CylDist: -1.4142135623730951"]
        );
    }

    #[test]
    fn pinned_fellow_dist_uses_kill_scalar_and_n0_rounding() {
        // Entity/Fellowship.GetDistanceScalar. The halfway scalar formats
        // to zero with the pinned N0 format. Z never affects the scalar.
        let cell = CellId(0x12340001);
        let source = member(EntityId(1), cell, 0.);
        for (other, delta, expected) in [
            (
                cell,
                Vec3::new(600., 0., 800.),
                "Peer | 2d: 600 | 3d: 1,000 | Scalar: 1",
            ),
            (
                cell,
                Vec3::new(900., 0., 0.),
                "Peer | 2d: 900 | 3d: 900 | Scalar: 0",
            ),
            (
                CellId(0x12340100),
                Vec3::ZERO,
                "Peer | 2d: 0 | 3d: 0 | Scalar: 0",
            ),
        ] {
            assert_eq!(
                fellow_line("Peer", source, EntityId(2), other, delta).unwrap(),
                expected
            );
        }
    }
}

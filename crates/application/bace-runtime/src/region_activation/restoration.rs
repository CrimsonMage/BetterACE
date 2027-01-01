//! Saved world objects retain their exact instance setup/scale, never a newer template.
use super::*;
/// Resolve once per prepared instance, independent of its model. Two
/// objects can share a setup and have opposite collision flags. Doors take
/// their live solidity from motion hooks. Player bodies use avatar admission.
pub(super) fn object_shape(
    setup: &CollisionSetup,
    scale: f32,
    source: &bace_content::WeenieV1,
) -> Result<Arc<CollisionShape>, String> {
    // ACE PartArray.GetStepDownHeight and Transition.ValidatePlacementTransition.
    // Only the three reviewed 10x imprisoned Monougas use this large-body path.
    let mut shape = if source.weenie_type == 10
        && matches!(source.weenie_id, 35748 | 87348 | 87352)
        && setup.id == 0x020016fe
        && scale == 10.
        && setup.step_down_height * scale > 10.
    {
        Arc::new(
            crate::world_admission::collision_shape(
                setup,
                scale,
                setup.step_up_height * scale,
                setup.step_down_height * scale * 0.5,
            )?
            .with_second_ground_probe()
            .map_err(|e| e.to_string())?,
        )
    } else {
        crate::world_admission::prepare_collision_shape(setup, scale)?
    };
    if source.weenie_type != 19
        && crate::player_entry::initial_physics_state(source, 0, false) & 4 != 0
    {
        Arc::make_mut(&mut shape).set_ethereal(true);
    }
    apply_ground_friction(&mut shape, source);
    Ok(shape)
}

/// ACE 47edade3 PhysicsObj.cs:3624 and Vitaeum a8b6e6cf2
/// physics_profile/kinematics.rs:41. An invalid material leaves the
/// previous coefficient intact. This is per actor, never a setup default.
pub(super) fn apply_ground_friction(
    shape: &mut Arc<CollisionShape>,
    source: &bace_content::WeenieV1,
) {
    if let Some(value) = source.properties.floats.iter().find(|f| f.id == 78) {
        Arc::make_mut(shape).set_friction(value.value);
    }
}

impl VerifiedRegionAssets {
    pub fn prepare_world_item_shape(
        &mut self,
        state: &bace_content::WeenieV1,
    ) -> Result<Arc<CollisionShape>, String> {
        let setup = state
            .properties
            .data_ids
            .iter()
            .find(|p| p.id == 1)
            .ok_or("saved world item has no setup")?
            .value;
        let scale = state
            .properties
            .floats
            .iter()
            .find(|p| p.id == 39)
            .map_or(1., |p| p.value) as f32;
        let mut budget = 16 * 1024 * 1024;
        let setup = CollisionSetup::decode(&read(&mut self.portal, setup, &mut budget)?)
            .map_err(|e| e.to_string())?;
        object_shape(&setup, scale, state)
    }
    pub fn prepare_world_spell_table(&mut self) -> Result<Arc<bace_dat::SpellTable>, String> {
        let mut budget = 64 * 1024 * 1024;
        self.portal
            .read_spell_table(&mut budget)
            .map_err(|e| e.to_string())
    }
}

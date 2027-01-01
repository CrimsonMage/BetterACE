//! Player launch assets from accepted equipment and the verified motion table.
use super::*;
use bace_combat::preparation::{
    PhysicalEquipment, PhysicalQualityFamily, PhysicalQualityProjection,
};
use bace_gameplay_api::weapon_combat::PhysicalMissileSpec;
pub(super) fn prepare_player_missile(
    dat: &PreparedAvatarDat,
    equipment: &[PhysicalEquipment<'_>],
    qualities: &[PhysicalQualityProjection],
    stats: &PlayerStatProjection,
    shapes: &BTreeMap<u32, Arc<bace_physics::CollisionShape>>,
) -> Result<Option<PhysicalMissileSpec>, String> {
    let Some(launcher) = equipment.iter().find(|e| e.location == 0x400000) else {
        return Ok(None);
    };
    let integer = |w: &bace_content::WeenieV1, id, default| {
        w.properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map_or(default, |p| p.value)
    };
    let floating = |w: &bace_content::WeenieV1, id, default| {
        w.properties
            .floats
            .iter()
            .find(|p| p.id == id)
            .map_or(default, |p| p.value)
    };
    let style = match integer(launcher.weenie, 46, 0) {
        0x10 => 0x8000003f,
        0x20 => 0x80000041,
        0x40 => 0x80000043,
        0x80 | 0x800 => 0x80000047,
        0x400 => 0x8000013b,
        _ => return Err("unsupported player missile stance".into()),
    };
    let ammo = if matches!(integer(launcher.weenie, 46, 0), 0x80 | 0x800) {
        launcher
    } else {
        // ACE 47edade3 Player_Inventory.cs:1927–1942 allows either slot
        // to be filled first. An unloaded bow has no launch specification.
        let Some(ammo) = equipment.iter().find(|e| e.location == 0x800000) else {
            return Ok(None);
        };
        let ammo_type = |item: &PhysicalEquipment<'_>| {
            item.weenie
                .properties
                .ints
                .iter()
                .find(|p| p.id == 50)
                .map(|p| p.value)
        };
        if matches!((ammo_type(launcher), ammo_type(ammo)), (Some(a), Some(b)) if a != b) {
            return Err("ammunition type does not match equipped launcher".into());
        }
        ammo
    };
    let shape = shapes
        .get(&ammo.weenie.weenie_id)
        .ok_or("verified ammunition collision shape missing")?;
    let radius = shape
        .spheres()
        .first()
        .ok_or("projectile setup sphere missing")?
        .radius;
    let ready = *dat
        .motions
        .style_defaults
        .get(&style)
        .ok_or("missile ready motion missing")?;
    let launch = crate::world_admission::transition_data(&dat.motions, style, ready, 0x4000001e)?;
    let launch_seconds =
        crate::world_admission::prepare_motion(launch, &dat.animations)?.duration_seconds();
    let reload =
        crate::world_admission::transition_data(&dat.motions, style, 0x4000001e, 0x40000016)
            .ok()
            .map(|d| crate::world_admission::prepare_motion(d, &dat.animations))
            .transpose()?
            .map_or(0., |m| m.duration_seconds());
    let mut recovery = crate::world_admission::transition_data(
        &dat.motions,
        style,
        if reload > 0. { 0x40000016 } else { 0x4000001e },
        ready,
    )?
    .clone();
    // Retail BowCombat 0x0300045a returns from Shoot with low 1, high 0,
    // rate -30. ACE AnimSequenceNode.set_animation_id:111 and the motion
    // driver clamp this to one inclusive frame. The timer uses exclusive ends.
    for segment in &mut recovery.animations {
        if segment.framerate < 0.
            && segment.high_frame >= 0
            && segment.high_frame <= segment.low_frame
        {
            segment.high_frame = segment
                .low_frame
                .checked_add(1)
                .ok_or("missile recovery frame overflow")?;
        }
    }
    let back =
        crate::world_admission::prepare_motion(&recovery, &dat.animations)?.duration_seconds();
    let speed = floating(launcher.weenie, 26, 20.);
    let speed = if speed == 0. { 20. } else { speed };
    let weapon_time = qualities
        .iter()
        .find(|p| {
            p.entity == launcher.entity && p.family == PhysicalQualityFamily::Int && p.stat == 49
        })
        .map_or(f64::from(integer(launcher.weenie, 49, 40)), |p| p.value)
        .max(0.);
    let animation_speed =
        bace_combat::physical::npc_reload_speed(stats.current_attributes[2], weapon_time as u32);
    Ok(Some(PhysicalMissileSpec {
        ammunition_count: u32::try_from(integer(ammo.weenie, 12, 1))
            .map_err(|_| "negative ammunition count")?,
        speed: speed as f32,
        radius,
        gravity: true,
        tracking: true,
        attack_motion: 0x4000001e,
        launch_seconds,
        duration_seconds: launch_seconds + reload / f64::from(animation_speed) + back,
        damage_modifier: floating(launcher.weenie, 63, 1.),
    }))
}

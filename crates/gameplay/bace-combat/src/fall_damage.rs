//! BetterACE landing damage policy, applied to an authoritative equivalent drop.

pub fn fall_damage(drop_meters: f64) -> u32 {
    const SAFE_DROP_METERS: f64 = 5.0;
    const DAMAGE_PER_METER: f64 = 2.0;
    if !drop_meters.is_finite() {
        return 0;
    }
    ((drop_meters - SAFE_DROP_METERS).max(0.0) * DAMAGE_PER_METER).floor() as u32
}

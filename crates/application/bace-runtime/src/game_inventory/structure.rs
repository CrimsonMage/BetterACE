//! Eternal kits (WCIDs 30247–30249) store signed Structure -1. Keep the
//! sentinel distinct from absent or exhausted charges in the unsigned view.
//! ACE Healer.DoHealing checks UnlimitedUse independently of UsesLeft.
use bace_content::WeenieV1;

pub(crate) fn structure(item: &WeenieV1) -> Result<Option<u32>, &'static str> {
    let Some(row) = item.properties.ints.iter().find(|row| row.id == 92) else {
        return Ok(None);
    };
    if row.value == -1
        && item.weenie_type == 28
        && item.properties.bools.iter().any(|p| p.id == 63 && p.value)
    {
        return Ok(Some(u32::MAX));
    }
    u32::try_from(row.value)
        .map(Some)
        .map_err(|_| "invalid item structure")
}

pub(crate) fn stored_structure(value: u32) -> Result<i32, std::num::TryFromIntError> {
    match value {
        u32::MAX => Ok(-1),
        other => i32::try_from(other),
    }
}

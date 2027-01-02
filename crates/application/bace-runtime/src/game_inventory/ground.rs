//! Player drops use a private timestamp in the existing Int64 property table.
//! It applies only to the specific world placement. It is not an item quality.
use bace_content::WeenieV1;
use bace_inventory::lifespan::{GroundRot, Lifespan};
use std::time::Duration;

// BetterACE native save extension. No ACE PropertyInt64 at the pinned revision
// has this ID. Neither appraisal nor login selects it.
const DROPPED_AT_MILLIS: u32 = 0xff01;

pub(crate) fn clear(item: &mut WeenieV1) {
    item.properties.int64s.retain(|p| p.id != DROPPED_AT_MILLIS);
}

pub(crate) fn drop_at_seconds(item: &mut WeenieV1, unix_seconds: i64) -> Result<(), String> {
    let millis = u64::try_from(unix_seconds)
        .ok()
        .and_then(|s| s.checked_mul(1000))
        .ok_or("invalid world release time")?;
    drop_at(item, millis)
}

pub(crate) fn drop_at(item: &mut WeenieV1, now: u64) -> Result<(), String> {
    let millis = i64::try_from(now).map_err(|_| "invalid drop time")?;
    super::set(&mut item.properties.int64s, DROPPED_AT_MILLIS, millis);
    Ok(())
}

/// Only a previously admitted drop may acquire the default five-minute clock.
/// ACE Landblock.RemoveWorldObjectInternal resets non-sentinel timers on pickup.
pub(crate) fn pickup(item: &mut WeenieV1) {
    clear(item);
    item.properties
        .floats
        .retain(|p| p.id != 44 || p.value == 0. || p.value == -1.);
}

pub(crate) fn deadline(id: u32, item: &WeenieV1) -> Option<u64> {
    if !(0x8000_0000..=0xffff_fffe).contains(&id)
        || !item.properties.generators.is_empty()
        || item
            .properties
            .instance_ids
            .iter()
            .any(|p| p.id == 6 && p.value != 0)
        || matches!(item.weenie_type, 10 | 11 | 15)
    {
        return None;
    }
    if let Some(timer) = Lifespan::from_item(item) {
        return Some(timer.due_millis());
    }
    let start = item
        .properties
        .int64s
        .iter()
        .find(|p| p.id == DROPPED_AT_MILLIS)?;
    let start = u64::try_from(start.value).ok()?;
    match GroundRot::heartbeat(id, item, false, false, Duration::ZERO) {
        GroundRot::Remaining(seconds) => start.checked_add((seconds * 1000.).ceil() as u64),
        GroundRot::Due => Some(start),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_inventory::set;

    #[test]
    fn clock_belongs_to_one_placement_and_survives_a_saved_state_read() {
        let mut item = WeenieV1 {
            schema_version: 1,
            weenie_id: 273,
            weenie_type: 51,
            class_name: "coin".into(),
            last_modified: None,
            properties: Default::default(),
        };
        let id = 0x80000001;
        assert_eq!(deadline(id, &item), None);
        drop_at(&mut item, 5000).unwrap();
        let bytes = bace_content_tools::compile_template(&item).unwrap();
        let mut item = bace_content_tools::decode(&bytes).unwrap();
        assert_eq!(deadline(id, &item), Some(305000));
        assert_eq!(deadline(0x70000001, &item), None);
        set(&mut item.properties.floats, 44, 3.25);
        assert_eq!(deadline(id, &item), Some(8250));
        pickup(&mut item);
        assert!(item.properties.floats.is_empty());
        assert_eq!(deadline(id, &item), None);
        drop_at(&mut item, 23000).unwrap();
        assert_eq!(deadline(id, &item), Some(323000));
        set(&mut item.properties.floats, 44, 0.);
        assert_eq!(deadline(id, &item), Some(23000));
        set(&mut item.properties.floats, 44, -1.);
        assert_eq!(deadline(id, &item), None);
        pickup(&mut item);
        assert_eq!(item.properties.floats[0].value, -1.);
        set(&mut item.properties.ints, 98, 1000);
        set(&mut item.properties.ints, 267, 3600);
        assert_eq!(deadline(id, &item), Some(4599001));
        set(&mut item.properties.instance_ids, 6, 91);
        assert_eq!(deadline(id, &item), None);
    }
}

//! Pinned ACE 47edade3 AdminCommands.HandleTeleportPoi and
//! DeveloperCommands.HandleTeleDungeon{Block,Name}. The blocking worker
//! sees one immutable accepted generation. The portal owner admits geometry.
use bace_content::{WeenieV1, WorldRecordV1};
use bace_gameplay_api::staff::StaffDestination;
use bace_storage_codec::{PackGeneration, PackKey, PackLookup};

pub(super) fn resolve(
    generation: &PackGeneration,
    dungeon: bool,
    name: &str,
) -> Result<StaffDestination, String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
        return Err("Invalid teleport destination name.".into());
    }
    if dungeon {
        return dungeon_destination(generation, name);
    }
    let list = name.eq_ignore_ascii_case("list");
    let mut names = Vec::new();
    let mut length = "All POIs: ".len();
    let result = search(generation, 22, 4096, 4 << 20, |id, bytes| {
        let WorldRecordV1::PointsOfInterest(row) = bace_content_tools::decode_world_record(bytes)?
        else {
            return Err("Invalid POI record.".into());
        };
        if u64::from(row.id) != id || row.name.len() > 256 || row.name.chars().any(char::is_control)
        {
            return Err("Invalid POI identity.".into());
        }
        if list {
            length += row.name.len() + 2;
            if length > 4096 {
                return Err("POI list exceeds the response limit.".into());
            }
            names.push(row.name.to_lowercase());
        } else if row.name.eq_ignore_ascii_case(name) {
            return Ok(Some(row.weenie_class_id));
        }
        Ok(None)
    })?;
    if list {
        names.sort_unstable();
        return Err(format!("All POIs: {}", names.join(", ")));
    }
    let Some(id) = result else {
        return Err(format!(
            r#"Location: "{name}" not found. Use "list" to display all valid locations."#
        ));
    };
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 1,
            id: id.into(),
        })
        .map_err(|e| e.to_string())?
    else {
        return Err("POI template unavailable.".into());
    };
    if record.schema() != 1 || record.bytes().len() > 16 << 20 {
        return Err("Invalid POI template.".into());
    }
    let template = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
    if template.weenie_id != id {
        return Err("POI template identity mismatch.".into());
    }
    destination(&template).ok_or_else(|| "POI has no destination.".into())
}

fn destination(template: &WeenieV1) -> Option<StaffDestination> {
    let p = &template
        .properties
        .positions
        .iter()
        .find(|p| p.id == 2)?
        .value;
    Some(StaffDestination {
        cell: p.obj_cell_id,
        origin: [p.position_x, p.position_y, p.position_z],
        rotation: [p.rotation_w, p.rotation_x, p.rotation_y, p.rotation_z],
    })
}

fn block(name: &str) -> Option<u32> {
    let hex = name
        .strip_prefix("0x")
        .or_else(|| name.strip_prefix("0X"))
        .unwrap_or(name);
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(if value >= 0xffff { value >> 16 } else { value })
}

fn dungeon_destination(
    generation: &PackGeneration,
    name: &str,
) -> Result<StaffDestination, String> {
    let block = block(name);
    let needle = name.to_lowercase();
    // The accepted class index has no portal-type or destination key. Walk
    // in WCID order on demand, retaining just one decoded template at a time.
    search(generation, 1, 100_000, 256 << 20, |id, bytes| {
        let template = bace_content_tools::decode(bytes).map_err(|e| e.to_string())?;
        if u64::from(template.weenie_id) != id {
            return Err("Portal template identity mismatch.".into());
        }
        if template.weenie_type != 7 {
            return Ok(None);
        }
        let Some(dest) = destination(&template) else {
            return Ok(None);
        };
        let matches = match block {
            Some(b) => dest.cell >> 16 == b,
            None => template
                .properties
                .strings
                .iter()
                .any(|p| p.id == 1 && p.value.to_lowercase().contains(&needle)),
        };
        Ok(matches.then_some(dest))
    })?
    .ok_or_else(|| match block {
        Some(b) => format!("Couldn't find dungeon {b:04X}"),
        None => format!("Couldn't find dungeon name {name}"),
    })
}

fn search<T>(
    generation: &PackGeneration,
    namespace: u16,
    mut remaining: usize,
    mut bytes: usize,
    mut visit: impl FnMut(u64, &[u8]) -> Result<Option<T>, String>,
) -> Result<Option<T>, String> {
    let mut cursor = Some(PackKey {
        namespace: namespace - 1,
        id: u64::MAX,
    });
    loop {
        let rows = generation.scan(cursor, 128).map_err(|e| e.to_string())?;
        if rows.is_empty() {
            return Ok(None);
        }
        for (key, entry) in rows {
            if key.namespace != namespace {
                return Ok(None);
            }
            cursor = Some(key);
            remaining = remaining.checked_sub(1).ok_or("Destination row limit.")?;
            let PackLookup::Record(record) = entry else {
                continue;
            };
            bytes = bytes
                .checked_sub(record.bytes().len())
                .ok_or("Destination byte limit.")?;
            if record.schema() != 1 {
                return Err("Unsupported destination record.".into());
            }
            if let Some(found) = visit(key.id, record.bytes())? {
                return Ok(Some(found));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ace_teledungeon_parses_hex_blocks_and_full_cells() {
        assert_eq!(block("a9b4"), Some(0xa9b4));
        assert_eq!(block("0xA9B40019"), Some(0xa9b4));
        assert_eq!(block("0XABCD"), Some(0xabcd));
        assert_eq!(block("Holtburg"), None);
    }

    #[test]
    #[ignore = "requires approved full native pack"]
    fn staff_destination_uses_authored_holtburg_poi_and_portal_coordinates() {
        let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let generation = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        // POI 72 -> WCID 42820, PositionType.Destination.
        let holtburg = resolve(&generation, false, "hoLTburg").unwrap();
        assert_eq!(holtburg.cell, 0xa9b4_0019);
        assert_eq!(holtburg.origin, [84., 7.1, 94.]);
        assert_eq!(holtburg.rotation, [0.996917, 0., 0., -0.078459]);
        let list = resolve(&generation, false, "LIST").unwrap_err();
        assert!(list.contains("holtburg"));
        assert!(
            resolve(&generation, false, "Holt")
                .unwrap_err()
                .contains("not found")
        );
        let portal = resolve(&generation, true, "0xA9B40019").unwrap();
        assert_eq!(portal.cell >> 16, 0xa9b4);
        assert_eq!(resolve(&generation, true, "A9B4").unwrap(), portal);
        assert!(resolve(&generation, true, "holtburg").is_ok());
    }
}

#[cfg(test)]
mod travel;

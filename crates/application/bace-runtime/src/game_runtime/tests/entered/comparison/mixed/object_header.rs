use super::*;

pub(super) struct CreatedObject {
    pub(super) id: u32,
    pub(super) class: u32,
    pub(super) item_type: u32,
    pub(super) name: String,
    pub(super) pose: Option<bace_wire::WirePosition>,
    pub(super) instance: u16,
    pub(super) server_control: u16,
    pub(super) teleport: u16,
    pub(super) force_position: u16,
    pub(super) container: Option<u32>,
}

pub(super) fn created(bytes: &[u8]) -> Option<CreatedObject> {
    // Pinned ACE WorldObject_Networking.cs writes model, physics, then the
    // WeenieDesc prefix through the optional Container field.
    let mut r = Reader::new(bytes);
    (r.u32().ok()? == Op::ObjectCreate.0).then_some(())?;
    let id = r.u32().ok()?;
    let [0x11, palettes, textures, parts] = <[u8; 4]>::try_from(r.take(4).ok()?).ok()? else {
        return None;
    };
    if palettes > 0 {
        r.packed_u32().ok()?;
    }
    for _ in 0..palettes {
        r.packed_u32().ok()?;
        r.take(2).ok()?;
    }
    for _ in 0..textures {
        r.take(1).ok()?;
        r.packed_u32().ok()?;
        r.packed_u32().ok()?;
    }
    for _ in 0..parts {
        r.take(1).ok()?;
        r.packed_u32().ok()?;
    }
    r.take((4 - r.position() % 4) % 4).ok()?;
    let flags = r.u32().ok()?;
    r.u32().ok()?;
    if flags & 0x10000 != 0 {
        let motion_bytes = usize::try_from(r.u32().ok()?).ok()?;
        if motion_bytes != 0 {
            r.take(motion_bytes).ok()?;
            r.u32().ok()?; // IsAutonomous.
        }
    } else if flags & 0x20000 != 0 {
        r.u32().ok()?;
    }
    let pose = if flags & 0x8000 != 0 {
        Some(bace_wire::WirePosition::decode(&mut r).ok()?)
    } else {
        None
    };
    r.take((flags & 0x1803).count_ones() as usize * 4).ok()?;
    if flags & 0x20 != 0 {
        r.take(8).ok()?;
    }
    if flags & 0x40 != 0 {
        let children = usize::try_from(r.u32().ok()?).ok()?;
        r.take(children.checked_mul(8)?).ok()?;
    }
    r.take((flags & 0x46380).count_ones() as usize * 4).ok()?;
    r.take((flags & 0x1c).count_ones() as usize * 12).ok()?;
    let mut sequence = Reader::new(r.take(18).ok()?);
    sequence.take(8).ok()?;
    let teleport = sequence.u16().ok()?;
    let server_control = sequence.u16().ok()?;
    let force_position = sequence.u16().ok()?;
    sequence.u16().ok()?;
    let instance = sequence.u16().ok()?;
    r.take((4 - r.position() % 4) % 4).ok()?;
    let game_flags = r.u32().ok()?;
    let name = r.string16(1024).ok()?;
    let class = r.packed_u32().ok()?;
    r.packed_u32().ok()?; // Icon.
    let item_type = r.u32().ok()?;
    let container = if game_flags & 0x4000 != 0 {
        let description = r.u32().ok()?;
        r.take((4 - r.position() % 4) % 4).ok()?;
        if description & 0x0400_0000 != 0 {
            r.u32().ok()?;
        }
        if game_flags & 1 != 0 {
            r.string16(1024).ok()?;
        }
        // Optional fields preceding Container in WorldObject.SerializeCreateObject.
        let bytes = (game_flags & 0x206).count_ones() as usize;
        let words = (game_flags & 0x3d00).count_ones() as usize;
        let dwords = (game_flags & 0x800b8).count_ones() as usize;
        r.take(bytes + 2 * words + 4 * dwords).ok()?;
        Some(r.u32().ok()?)
    } else {
        None
    };
    Some(CreatedObject {
        id,
        class,
        item_type,
        name,
        pose,
        instance,
        server_control,
        teleport,
        force_position,
        container,
    })
}

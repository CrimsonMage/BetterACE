//! Freeze the admitted victim model using pinned ACE Creature_Death.CreateCorpse
//! and Corpse.CalculateObjDesc. GDLE Monster.CreateCorpse also captures the model
//! and reinitializes it with the victim's setup and motion table.
use bace_content::{AnimationPart, Palette, TextureMap, WeenieV1};
use bace_wire::ObjectDescription;

pub(super) fn freeze_appearance(
    corpse: &mut WeenieV1,
    appearance: &ObjectDescription,
    victim: &WeenieV1,
) -> Result<(), String> {
    use crate::game_inventory::set;

    if corpse.weenie_type != 14 || appearance.game.name.trim().is_empty() {
        return Err("PVE corpse appearance source".into());
    }
    let treasure = victim
        .properties
        .bools
        .iter()
        .any(|p| p.id == 120 && p.value);
    let properties = &mut corpse.properties;
    let prefix = if treasure {
        set(&mut properties.data_ids, 1, 0x02000ec4);
        set(&mut properties.data_ids, 2, 0x0900019b);
        set(&mut properties.data_ids, 3, 0x200000c2);
        set(&mut properties.floats, 39, f64::from(0.4f32));
        "Treasure"
    } else {
        let physics = &appearance.physics.options;
        let setup = physics.setup.ok_or("PVE corpse victim setup absent")?;
        let motion = physics
            .motion_table
            .ok_or("PVE corpse victim motion table absent")?;
        set(&mut properties.data_ids, 1, setup);
        set(&mut properties.data_ids, 2, motion);
        // Sound and collision flags come from the corpse, as in ACE.
        properties
            .data_ids
            .retain(|row| !matches!(row.id, 6 | 7 | 22));
        if let Some(id) = appearance.model.palette_id {
            set(&mut properties.data_ids, 6, id);
        }
        if let Some(id) = physics.physics_table {
            set(&mut properties.data_ids, 22, id);
        }
        if let Some(scale) = physics.scale {
            set(&mut properties.floats, 39, f64::from(scale));
        }
        properties.animation_parts = appearance
            .model
            .parts
            .iter()
            .map(|part| AnimationPart {
                index: part.part_index,
                animation_id: part.animation_id,
            })
            .collect();
        properties.palettes = appearance
            .model
            .palettes
            .iter()
            .map(|palette| Palette {
                sub_palette_id: palette.palette_id,
                offset: u16::from(palette.offset),
                length: u16::from(palette.length),
            })
            .collect();
        properties.texture_maps = appearance
            .model
            .textures
            .iter()
            .map(|texture| TextureMap {
                part_index: texture.part_index,
                old_texture: texture.old_texture,
                new_texture: texture.new_texture,
            })
            .collect();
        "Corpse"
    };
    set(
        &mut properties.strings,
        1,
        format!("{prefix} of {}", appearance.game.name),
    );
    Ok(())
}

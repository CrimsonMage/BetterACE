//! ACE 47edade3 Player_Character.HandleActionFinishBarber and SetupConst.
//! Check pairs from a single strip so two individually valid textures cannot
//! be spliced. The caller supplies only the authenticated player's DAT gender.
use crate::{FaceTextures, PreparedGender};
use bace_gameplay_api::{BarberAppearance, UiError};

pub fn approve(
    heritage: u32,
    gender: &PreparedGender,
    current: BarberAppearance,
    mut fields: [u32; 14],
    bound: u32,
    reserved: u32,
) -> Result<BarberAppearance, UiError> {
    let [
        palette,
        head,
        hair,
        old_hair,
        eye,
        old_eye,
        nose,
        old_nose,
        mouth,
        old_mouth,
        skin,
        hair_color,
        eye_color,
        setup,
    ] = fields;
    if reserved != 0
        || bound > 1
        || !matches!(gender.gender, 1 | 2)
        || palette != gender.palette_base
        || !gender.skin_palettes.contains(&skin)
        || !gender.eye_palettes.contains(&eye_color)
        || !gender
            .hair_palette_sets
            .iter()
            .any(|set| set.contains(&hair_color))
        || !gender.noses.contains(&FaceTextures {
            old: old_nose,
            new: nose,
        })
        || !gender.mouths.contains(&FaceTextures {
            old: old_mouth,
            new: mouth,
        })
    {
        return Err(UiError::Invalid);
    }
    let eyes = FaceTextures {
        old: old_eye,
        new: eye,
    };
    let compatible_setup =
        setup == gender.setup || extra_setups(heritage, gender.gender).contains(&setup);
    let style_ok = if head == 0 && matches!(heritage, 6 | 12 | 13) {
        // Gearknight and Olthoi meshes can carry body textures in the
        // creation metadata. Zero means leave those alone in ACE. Do not
        // accept a replacement for the body's first texture as a haircut.
        fields[2..4].copy_from_slice(&current.fields[2..4]);
        current.fields[1] == 0
            && ([hair, old_hair] == [0; 2] || [hair, old_hair] == current.fields[2..4])
            && gender.hair.iter().any(|style| style.multiple_parts)
            && (compatible_setup || setup == current.fields[13])
            && gender.eyes.iter().any(|e| e.normal == eyes)
    } else {
        gender.hair.iter().any(|style| {
            !style.multiple_parts
                && style.head_object == Some(head)
                && style.texture
                    == Some(FaceTextures {
                        old: old_hair,
                        new: hair,
                    })
                && (compatible_setup || setup == style.alternate_setup)
                && gender
                    .eyes
                    .iter()
                    .any(|e| (if style.bald { e.bald } else { e.normal }) == eyes)
        })
    };
    if !style_ok {
        return Err(UiError::Invalid);
    }
    let motion = match (heritage, gender.gender, bound) {
        (9, 1, 0) => 0x0900020b,
        (9, 1, 1) => 0x0900020e,
        (9, 2, 0) => 0x0900020a,
        (9, 2, 1) => 0x0900020d,
        _ => current.motion,
    };
    let cut = BarberAppearance { fields, motion };
    validate_ids(cut)?;
    Ok(cut)
}

pub(crate) fn validate_ids(cut: BarberAppearance) -> Result<(), UiError> {
    let ids = cut.fields;
    if ids[0] >> 24 != 4
        || (ids[1] != 0 && ids[1] >> 24 != 1)
        || (ids[1..4] != [0; 3] && (ids[2] >> 24 != 5 || ids[3] >> 24 != 5))
        || ids[4..10].iter().any(|id| id >> 24 != 5)
        || ids[10..13].iter().any(|id| id >> 24 != 4)
        || ids[13] >> 24 != 2
        || cut.motion >> 24 != 9
    {
        return Err(UiError::Invalid);
    }
    Ok(())
}

fn extra_setups(heritage: u32, gender: u32) -> &'static [u32] {
    match (heritage, gender) {
        (5, 1) => &[0x0200196f, 0x02001a5f],
        (5, 2) => &[0x02001970, 0x02001a5e],
        (10, 1) => &[0x0200196e, 0x02001a5d],
        (10, 2) => &[0x0200196d, 0x02001a5c],
        (11, 1) => &[0x02001a9c, 0x02001a9e, 0x02001a9d, 0x02001a96],
        (11, 2) => &[0x02001aa0, 0x02001a9f, 0x02001aa1, 0x02001aa2],
        _ => &[],
    }
}

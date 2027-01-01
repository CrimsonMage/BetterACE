//! Cold asset preparation. All archive operations stay off the simulation and
//! network owners. Resource keys are selected by the approved CharGen rows.
use super::*;
use crate::{
    character_assets::PreparedCharacterAssets,
    player_entry::{PlayerAppearanceOptions, PreparedEntryAppearanceAssets, prepare_player_model},
    region_activation::{RegionAssetManifest, VerifiedRegionAssets},
};
use bace_content::WeenieV1;
use bace_storage_codec::PlayerSaveV6;

pub(super) fn prepare(
    manifest: RegionAssetManifest,
    assets: Arc<PreparedCharacterAssets>,
    mut player: PlayerSaveV6,
    equipment: Vec<WeenieV1>,
    request: BarberFields,
) -> Result<Prepared, String> {
    let source = &player.player.entity.state;
    let int = |id| {
        source
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.value)
            .ok_or("barber heritage or gender missing")
    };
    let heritage = int(188)? as u32;
    let gender = int(113)?;
    let chargen = assets.char_gen();
    let sex = chargen
        .heritage_groups
        .get(&heritage)
        .and_then(|h| h.genders.get(&gender))
        .ok_or("missing barber gender")?;
    let current = barber_appearance(&player).ok_or("incomplete barber appearance")?;
    let mut archive = manifest.portal_archive()?;
    let mut palettes = BTreeMap::new();
    if sex.hair_colors.len() > 4096 {
        return Err("barber palette capacity".into());
    }
    for &id in sex.hair_colors.iter().chain([&sex.skin_palette_set]) {
        if let std::collections::btree_map::Entry::Vacant(entry) = palettes.entry(id) {
            let bytes = archive.read(id).map_err(|e| e.to_string())?;
            let set = bace_dat::DatPaletteSet::decode(&bytes).map_err(|e| e.to_string())?;
            if set.id != id {
                return Err("barber palette identity".into());
            }
            entry.insert(set);
        }
    }
    let gender = crate::character_preparation::prepare_gender(gender as u32, sex, &palettes)
        .map_err(|e| e.to_string())?;
    let cut = bace_character::barber::approve(
        heritage,
        &gender,
        current,
        request.appearance,
        request.bound,
        request.reserved,
    )
    .map_err(|_| "invalid barber selection")?;
    set_barber_appearance(&mut player, cut);
    player.validate().map_err(|e| e.to_string())?;
    let source = &player.player.entity.state;
    let motion_changed = current.motion != cut.motion;
    if motion_changed || cut.fields[13] != current.fields[13] {
        // A cosmetic change must never save a character that cannot be read
        // back through the normal avatar setup and animation preparation.
        VerifiedRegionAssets::open(&manifest)?.prepare_avatar_dat(source)?;
    }
    let items: Vec<_> = equipment.iter().collect();
    let sources: Vec<_> = std::iter::once(source)
        .chain(items.iter().copied())
        .collect();
    let appearance = PreparedEntryAppearanceAssets::prepare(&mut archive, &sources)?;
    let model = prepare_player_model(
        source,
        &items,
        PlayerAppearanceOptions {
            show_helm: player.player.metadata.options2 & 0x100000 != 0,
            show_cloak: player.player.metadata.options2 & 0x800000 != 0,
            default_hair_texture: player.player.metadata.default_hair_texture,
            hair_texture: player.player.metadata.hair_texture,
        },
        &appearance.borrowed(chargen),
    )?
    .model;
    Ok(Prepared {
        cut,
        model,
        motion_changed,
    })
}

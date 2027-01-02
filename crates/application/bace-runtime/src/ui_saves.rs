//! Lossless adapters between character UI state and frozen player schema 3.
use bace_gameplay_api::{CharacterUi, UiShortcut};
use bace_storage_codec::{
    ComponentPreferenceV1, PlayerSaveV6, SaveCodecError, ShortcutSaveV1, SpellFavoriteV1,
};
pub fn restore_ui(saved: &PlayerSaveV6) -> Result<CharacterUi, SaveCodecError> {
    saved.validate()?;
    let metadata = &saved.player.metadata;
    let mut value = CharacterUi {
        barber: barber_appearance(saved),
        display_title: display_title(saved)?,
        chess: [181, 182, 183, 184].map(|id| {
            saved
                .player
                .entity
                .state
                .properties
                .ints
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
        }),
        options1: metadata.options1,
        options2: metadata.options2,
        filters: saved.ui.spellbook_filters,
        shortcuts: saved
            .ui
            .shortcuts
            .iter()
            .map(|s| UiShortcut {
                index: s.index,
                object: s.object_id,
                spell: s.spell_id,
                layer: s.layer,
            })
            .collect(),
        bars: Default::default(),
        components: saved
            .ui
            .desired_components
            .iter()
            .map(|v| (v.template_id, v.quantity))
            .collect(),
        gameplay: saved.ui.gameplay_options.clone(),
    };
    let mut favorites = metadata.spell_favorites.clone();
    favorites.sort_by_key(|v| (v.bar, v.position));
    for favorite in favorites {
        let bar = value
            .bars
            .get_mut(
                favorite
                    .bar
                    .checked_sub(1)
                    .ok_or(SaveCodecError::Invalid("spell bar"))? as usize,
            )
            .ok_or(SaveCodecError::Invalid("spell bar"))?;
        if favorite.position as usize != bar.len() + 1 {
            return Err(SaveCodecError::Invalid("noncontiguous spell bar"));
        }
        bar.push(favorite.spell_id);
    }
    bace_character::ui::validate(&value).map_err(|_| SaveCodecError::Invalid("saved UI"))?;
    Ok(value)
}
pub fn freeze_ui(
    saved: &PlayerSaveV6,
    value: &CharacterUi,
    revision: u64,
) -> Result<PlayerSaveV6, SaveCodecError> {
    saved.validate()?;
    bace_character::ui::validate(value).map_err(|_| SaveCodecError::Invalid("UI state"))?;
    if revision <= saved.player.entity.mutation_revision {
        return Err(SaveCodecError::Invalid("UI revision must advance"));
    }
    let mut next = saved.clone();
    set_chess_stats(&mut next, value.chess);
    if value.display_title != display_title(saved)? {
        set_display_title(&mut next, value.display_title)?;
    }
    if let Some(appearance) = value.barber
        && Some(appearance) != barber_appearance(saved)
    {
        set_barber_appearance(&mut next, appearance);
    }
    next.player.entity.mutation_revision = revision;
    next.player.metadata.options1 = value.options1;
    next.player.metadata.options2 = value.options2;
    next.player.metadata.spell_favorites = value
        .bars
        .iter()
        .enumerate()
        .flat_map(|(bar, spells)| {
            spells
                .iter()
                .enumerate()
                .map(move |(position, spell)| SpellFavoriteV1 {
                    spell_id: *spell,
                    bar: bar as u32 + 1,
                    position: position as u32 + 1,
                })
        })
        .collect();
    next.ui.shortcuts = value
        .shortcuts
        .iter()
        .map(|s| ShortcutSaveV1 {
            index: s.index,
            object_id: s.object,
            spell_id: s.spell,
            layer: s.layer,
        })
        .collect();
    next.ui.spellbook_filters = value.filters;
    next.ui.desired_components = value
        .components
        .iter()
        .map(|(id, n)| ComponentPreferenceV1 {
            template_id: *id,
            quantity: *n,
        })
        .collect();
    next.ui.gameplay_options = value.gameplay.clone();
    next.validate()?;
    Ok(next)
}
pub(crate) fn display_title(saved: &PlayerSaveV6) -> Result<u32, SaveCodecError> {
    let value = saved
        .player
        .entity
        .state
        .properties
        .ints
        .iter()
        .find(|p| p.id == 261)
        .map_or(0, |p| p.value as u32);
    if value != 0 && !saved.player.metadata.titles.contains(&value) {
        return Err(SaveCodecError::Invalid("unearned display title"));
    }
    Ok(value)
}
pub(crate) fn set_display_title(
    saved: &mut PlayerSaveV6,
    title: u32,
) -> Result<(), SaveCodecError> {
    if title > bace_character::CharacterServiceState::MAX_TITLE
        || title != 0 && !saved.player.metadata.titles.contains(&title)
    {
        return Err(SaveCodecError::Invalid("invalid display title"));
    }
    crate::game_inventory::set(
        &mut saved.player.entity.state.properties.ints,
        261,
        title as i32,
    );
    Ok(())
}
pub fn project_ui(
    value: &CharacterUi,
    description: &mut bace_wire::PlayerDescription,
) -> Result<(), SaveCodecError> {
    bace_character::ui::validate(value).map_err(|_| SaveCodecError::Invalid("UI projection"))?;
    bace_replication::project_ui(value, description);
    Ok(())
}

// ACE PropertyDataId keys in GameEventStartBarber order, skipping the
// Character.HairTexture and DefaultHairTexture metadata pair.
pub(crate) fn barber_appearance(
    saved: &PlayerSaveV6,
) -> Option<bace_gameplay_api::BarberAppearance> {
    let ids = &saved.player.entity.state.properties.data_ids;
    let get = |id| ids.iter().find(|p| p.id == id).map(|p| p.value);
    Some(bace_gameplay_api::BarberAppearance {
        fields: [
            get(6)?,
            get(18).unwrap_or(0),
            saved.player.metadata.hair_texture,
            saved.player.metadata.default_hair_texture,
            get(9)?,
            get(12)?,
            get(10)?,
            get(13)?,
            get(11)?,
            get(14)?,
            get(17)?,
            get(15)?,
            get(16)?,
            get(1)?,
        ],
        motion: get(2)?,
    })
}

pub(crate) fn set_barber_appearance(
    saved: &mut PlayerSaveV6,
    appearance: bace_gameplay_api::BarberAppearance,
) {
    let ids = &mut saved.player.entity.state.properties.data_ids;
    let fields = appearance.fields;
    for (id, index) in [
        (6, 0),
        (18, 1),
        (9, 4),
        (12, 5),
        (10, 6),
        (13, 7),
        (11, 8),
        (14, 9),
        (17, 10),
        (15, 11),
        (16, 12),
        (1, 13),
    ] {
        if fields[index] != 0 {
            crate::game_inventory::set(ids, id, fields[index]);
        }
    }
    crate::game_inventory::set(ids, 2, appearance.motion);
    saved.player.metadata.hair_texture = fields[2];
    saved.player.metadata.default_hair_texture = fields[3];
}

pub(crate) fn set_chess_stats(saved: &mut PlayerSaveV6, stats: [Option<i32>; 4]) {
    for (id, value) in [181, 182, 183, 184].into_iter().zip(stats) {
        if let Some(value) = value {
            crate::game_inventory::set(&mut saved.player.entity.state.properties.ints, id, value);
        }
    }
}

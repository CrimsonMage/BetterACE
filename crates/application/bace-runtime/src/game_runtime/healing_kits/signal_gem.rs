//! ACE Gem.ActOnUse and WorldObject_Use.OnActivate. Read the accepted
//! item instance so an active item cannot change programs during publication.
use bace_content::WeenieV1;
use bace_simulation::PreparedSignalGem;

/// CraftTool.ActOnUse is empty. Only the single OnUse sound is eligible
/// here, never a UseWithTarget or a script that also changes game state.
pub(super) fn tool_sound(source: &WeenieV1) -> Option<(u32, u32)> {
    if source.weenie_type != 44 || source.weenie_id == 0 {
        return None;
    }
    let p = &source.properties;
    let int = |id| p.ints.iter().find(|v| v.id == id).map(|v| v.value);
    let [set] = p.emotes.as_slice() else {
        return None;
    };
    let [action] = set.actions.as_slice() else {
        return None;
    };
    if int(16)? & 8 == 0
        || int(119) == Some(0)
        || int(83).unwrap_or(2) != 2
        || set.category != 7
        || set.probability != 1.
        || set.quest.is_some()
        || action.r#type != 9
        || action.delay != 0.
        || crate::player_assets::prepare_item_activation_requirements(source).ok()?
            != Default::default()
    {
        return None;
    }
    let sound = action.sound.filter(|id| (1..=0xcc).contains(id))?;
    Some((source.weenie_id, sound))
}

pub(super) fn is_signal_gem(source: &WeenieV1) -> bool {
    source.weenie_type == 38
        && source
            .properties
            .strings
            .iter()
            .any(|p| p.id == 51 && !p.value.trim().is_empty())
}

pub(super) fn prepare(source: &WeenieV1) -> Result<PreparedSignalGem, String> {
    let props = &source.properties;
    let int = |id| props.ints.iter().find(|p| p.id == id).map(|p| p.value);
    if source.weenie_id == 0 || !is_signal_gem(source) || int(119) == Some(0) || int(16) != Some(8)
    {
        return Err("inactive or unusable signal gem".into());
    }
    let signal = props
        .strings
        .iter()
        .find(|p| {
            p.id == 51
                && !p.value.trim().is_empty()
                && p.value.len() <= 4096
                && !p.value.contains('\0')
        })
        .ok_or("invalid gem signal")?
        .value
        .clone();
    let activation = crate::player_assets::prepare_item_activation_requirements(source)?;
    if !activation
        .cooldown
        .is_some_and(|g| (1..0x8000).contains(&g))
    {
        return Err("missing gem cooldown group".into());
    }
    let seconds = props
        .floats
        .iter()
        .find(|p| p.id == 167 && p.value > 0. && p.value <= 86400.)
        .ok_or("invalid gem cooldown duration")?
        .value;
    let announcement = match (int(83).unwrap_or(2), props.emotes.as_slice()) {
        (2, []) => None,
        (2050, [set]) if set.category == 8 && set.probability == 1. => {
            let [action] = set.actions.as_slice() else {
                return Err("unsupported gem activation chain".into());
            };
            if action.r#type != 18 || action.delay != 0. {
                return Err("unsupported gem activation action".into());
            }
            Some(
                action
                    .message
                    .as_ref()
                    .filter(|s| !s.is_empty() && s.len() <= 4096 && !s.contains('\0'))
                    .ok_or("invalid gem activation text")?
                    .clone(),
            )
        }
        _ => return Err("unsupported gem activation".into()),
    };
    Ok(PreparedSignalGem {
        template: source.weenie_id,
        activation,
        seconds,
        signal,
        announcement,
    })
}

#[cfg(test)]
#[test]
#[ignore = "requires accepted full BACE_WORLD_MANIFEST"]
fn approved_signal_gems_match_groups_use_signals_and_activation() {
    use bace_storage_codec::{PackKey, PackLookup};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    for (id, group, signal) in [
        (40340, 51, "UseSkullofOneThousandTorments"),
        (40344, 50, "UseCrystalofSpectralBlood"),
        (41945, 50, "mhoireflagboss"),
        (42490, 51, "UseEnchantedManaStone"),
        (42710, 51, "UseAlignedManaStone"),
        (42729, 51, "gytower"),
        (43207, 500, "nexus1"),
        (43208, 500, "nexus2"),
        (43209, 500, "nexus3"),
        (43259, 500, "sparkport"),
        (44125, 500, "UseScryingOn44129"),
        (44126, 500, "UseScryingOn71396"),
        (44128, 500, "UseScryingOn71397"),
        (71395, 500, "UseScryingOn71398"),
        (72745, 51, "OpenRift"),
        (72746, 51, "CloseRift"),
    ] {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing gem {id}");
        };
        let mut source = bace_content_tools::decode(record.bytes()).unwrap();
        let profile = prepare(&source).unwrap_or_else(|e| panic!("gem {id}: {e}"));
        assert_eq!(profile.activation.cooldown, Some(group));
        assert_eq!(profile.seconds, if group == 50 { 3. } else { 10. });
        assert_eq!(profile.signal, signal);
        assert_eq!(
            profile.announcement.as_deref(),
            (id == 40344).then_some("The jewel swirls with a blood red color.")
        );
        if id == 40344 {
            source.properties.emotes[0].actions[0].delay = 1.;
            assert!(prepare(&source).is_err());
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires accepted full BACE_WORLD_MANIFEST"]
fn approved_crucible_halves_are_sound_only_and_other_tools_do_not_match() {
    use bace_storage_codec::{PackKey, PackLookup};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    for id in [71273, 71297, 36897, 41718] {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing tool {id}");
        };
        let mut source = bace_content_tools::decode(record.bytes()).unwrap();
        assert_eq!(
            tool_sound(&source),
            matches!(id, 71273 | 71297).then_some((id as u32, 1))
        );
        source.properties.emotes[0].actions[0].delay = 1.;
        assert!(tool_sound(&source).is_none());
    }
}

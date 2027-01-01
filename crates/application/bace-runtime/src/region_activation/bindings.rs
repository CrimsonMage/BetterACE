//! Cold binding-object metadata from accepted authored region roots.
use super::PreparedRegionActivation;
use bace_interactions::BindingKind;
use bace_simulation::{PreparedBindingObject, PreparedGeneratorRegion};
use bace_types::EntityId;
use std::{collections::BTreeSet, sync::Arc};

pub(crate) fn prepare_binding_objects(
    assets: &mut super::VerifiedRegionAssets,
    prepared: &PreparedRegionActivation,
    region: &PreparedGeneratorRegion,
) -> Result<Vec<PreparedBindingObject>, String> {
    let roots: BTreeSet<_> = region.roots.iter().map(|root| root.entity).collect();
    let mut seen = BTreeSet::new();
    let mut objects = Vec::new();
    for instance in prepared
        .content
        .instances
        .iter()
        .filter(|instance| !instance.source.is_link_child)
    {
        let kind = match instance.template.weenie_type {
            25 => BindingKind::Lifestone,
            27 => BindingKind::PkAltar,
            65 => BindingKind::Allegiance,
            _ => continue,
        };
        let entity = EntityId(instance.source.guid);
        if entity.0 == 0 || !roots.contains(&entity) || !seen.insert(entity) {
            return Err("binding object has no unique admitted region root".into());
        }
        let use_radius = instance
            .template
            .properties
            .floats
            .iter()
            .find(|property| property.id == 54)
            .map_or(0.6_f32, |property| property.value as f32);
        if !use_radius.is_finite() || !(0.0..=100.0).contains(&use_radius) {
            return Err("binding object authored UseRadius is invalid".into());
        }
        let use_message = instance
            .template
            .properties
            .strings
            .iter()
            .find(|property| property.id == 18)
            .map_or("", |property| property.value.as_str());
        if use_message.len() > 4096 || objects.len() >= 4096 {
            return Err("binding object source message/capacity".into());
        }
        objects.push(PreparedBindingObject {
            entity,
            kind,
            use_radius,
            altar: if kind == BindingKind::PkAltar {
                Some(Arc::new(prepare_altar(assets, &instance.template)?))
            } else {
                None
            },
            use_message: Arc::from(use_message),
        });
    }
    Ok(objects)
}

// PKModifier.ActOnUse animates the switch itself. Resolve the same default
// motion table links as ACE MotionTable.GetAnimationLength on the cold lane.
fn prepare_altar(
    assets: &mut super::VerifiedRegionAssets,
    template: &bace_content::WeenieV1,
) -> Result<bace_interactions::bindings::PkAltar, String> {
    use bace_interactions::bindings::{AltarAnimation, PkAltar};
    let props = &template.properties;
    let did = |id| {
        props
            .data_ids
            .iter()
            .find(|p| p.id == id && p.value != 0)
            .map(|p| p.value)
    };
    let text = |id| {
        props
            .strings
            .iter()
            .find(|p| p.id == id)
            .map_or("", |p| p.value.as_str())
    };
    let modifier = props
        .ints
        .iter()
        .find(|p| p.id == 99)
        .and_then(|p| i8::try_from(p.value).ok())
        .ok_or("missing PK level modifier")?;
    let data = assets.prepare_avatar_action_data(template)?;
    let motion = |command: u32| -> Result<AltarAnimation, String> {
        let duration = super::recalls::source_animation_length(&data.table, command, |id| {
            data.animations.get(&id).map(|a| a.num_frames as usize)
        })?;
        Ok(AltarAnimation {
            motion: command,
            ticks: (f64::from(duration) * 30.).ceil() as u64,
        })
    };
    let altar = PkAltar {
        modifier,
        minimum_seconds: props
            .floats
            .iter()
            .find(|p| p.id == 50)
            .map_or(0., |p| p.value),
        success: motion(did(25).unwrap_or(0x1000_0051))?,
        failure: did(26).map(motion).transpose()?,
        name: text(1).into(),
        already: text(22).into(),
        unavailable: text(26).into(),
    };
    if !altar.valid() {
        return Err("invalid PK altar source".into());
    }
    Ok(altar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region_activation::{RegionAssetManifest, VerifiedRegionAssets};
    use bace_storage_codec::{PackKey, PackLookup};
    use std::path::PathBuf;
    #[test]
    #[ignore = "requires approved retail DATs and the accepted full world pack"]
    fn approved_pk_altar_templates_resolve_success_fallback_and_failure_links() {
        let directory = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
        let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let pack = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        let mut assets = VerifiedRegionAssets::open(&RegionAssetManifest {
            portal: directory.join("client_portal.dat"),
            cell: directory.join("client_cell_1.dat"),
            portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4"
                .into(),
            cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
            store: None,
        })
        .unwrap();
        for (id, modifier, failure) in [
            (854, 1, None),
            (855, -1, Some(0x1000_0052)),
            (8510, -1, None),
            (29034, 1, None),
        ] {
            let PackLookup::Record(record) = pack.lookup(PackKey { namespace: 1, id }).unwrap()
            else {
                panic!("missing altar {id}")
            };
            let w = bace_content_tools::decode(record.bytes()).unwrap();
            let altar =
                prepare_altar(&mut assets, &w).unwrap_or_else(|e| panic!("altar {id}: {e}"));
            assert_eq!(altar.modifier, modifier);
            assert_eq!(altar.minimum_seconds, 900.);
            assert_eq!(altar.success.motion, 0x1000_0051);
            assert_eq!(altar.failure.map(|f| f.motion), failure);
        }
    }
}

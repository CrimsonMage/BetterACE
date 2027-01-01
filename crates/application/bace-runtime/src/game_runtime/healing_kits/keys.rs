//! ACE Key.HandleActionUseOnTarget and Lock.cs. Use the same bounded item
//! receipt service as kits, but never request a heal motion or skill check.
use super::*;
use bace_content::WeenieV1;
use bace_simulation::PreparedKey;

pub(super) fn prepare(source: &WeenieV1, template: &WeenieV1) -> Result<PreparedKey, String> {
    if source.weenie_type != 22
        || template.weenie_type != 22
        || source.weenie_id != template.weenie_id
    {
        return Err("key template mismatch".into());
    }
    let code = source
        .properties
        .strings
        .iter()
        .find(|p| p.id == 13)
        .map(|p| p.value.clone());
    if code
        .as_ref()
        .is_some_and(|s| s.len() > 1024 || s.contains('\0'))
    {
        return Err("invalid key code".into());
    }
    let flag = |id| {
        source
            .properties
            .bools
            .iter()
            .any(|p| p.id == id && p.value)
    };
    let int = |state: &WeenieV1, id| {
        state
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.value)
    };
    let maximum = |state: &WeenieV1| {
        int(state, 91)
            .map(u32::try_from)
            .transpose()
            .map_err(|_| "negative maximum key uses")
    };
    Ok(PreparedKey {
        code,
        opens_any_lock: flag(62),
        unlimited_use: flag(63),
        max_structure: maximum(source)?,
        template_value: int(template, 19),
        template_max_structure: maximum(template)?,
        activation: Some(crate::player_assets::prepare_item_activation_requirements(
            source,
        )?),
    })
}

impl GameRuntime {
    /// Keep spatial delivery independent of the issuer disconnecting after
    /// commit. Retain a blocked publication before advancing the sequence.
    pub(super) fn publish_unlock(&mut self) -> Result<bool, String> {
        let Some(p) = self.healing_kits.pending.as_ref() else {
            return Ok(true);
        };
        let Some(incarnation) = p.lock_incarnation else {
            return Ok(true);
        };
        if !p
            .completion
            .as_ref()
            .is_some_and(|c| c.committed && c.ticket.unlock == Some(p.target))
        {
            return Ok(true);
        }
        let target = p.target;
        if self.visibility.service.lock_incarnation(target) == Some(incarnation) {
            if !self.observer_room(1, 128) {
                return Ok(false);
            }
            let sound = bace_wire::CombatEffect::Sound {
                object_id: target.0,
                sound_id: 0x93,
                volume: 1.,
            }
            .encode(1024, self.limits.message_bytes)
            .map_err(|e| e.to_string())?;
            let property = self
                .visibility
                .service
                .project_lock_change(target, false)
                .map_err(|e| format!("unlock property: {e:?}"))?;
            self.retain_observer_messages(vec![(
                target,
                vec![
                    property,
                    bace_replication::ReplicationMessage {
                        queue: 10,
                        bytes: sound,
                    },
                ],
            )])?;
        }
        self.healing_kits
            .pending
            .as_mut()
            .expect("retained key request")
            .lock_incarnation = None;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the full BACE_WORLD_MANIFEST"]
    fn skeleton_key_privilege_is_the_authored_flag_not_the_name() {
        let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let generation = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        let template = |id| {
            use bace_storage_codec::{PackKey, PackLookup};
            let PackLookup::Record(r) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
            else {
                panic!("missing {id}")
            };
            bace_content_tools::decode(r.bytes()).unwrap()
        };
        for (id, code, uses, universal) in [
            (30258, None, 1, true),
            (25972, Some("DecrepitTowerKey"), 3, false),
            (37620, Some("grandcasinokey"), 25, false),
        ] {
            let item = template(id);
            let profile = prepare(&item, &item).unwrap();
            assert_eq!(
                (
                    profile.code.as_deref(),
                    profile.opens_any_lock,
                    profile.max_structure
                ),
                (code, universal, Some(uses))
            );
            assert!(!profile.unlimited_use);
        }
        let storage = template(23194);
        assert!(prepare(&storage, &storage).is_err());
    }
}

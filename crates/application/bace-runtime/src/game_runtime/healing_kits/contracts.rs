//! Pinned ACE Gem.UseGem and WorldObject_Use.OnEmote.
//! The ordinary contract gem has no stamp. Activation-only attunement tablets
//! and shards must have a matching quest script, without falling back to Use.
use bace_content::WeenieV1;
use bace_simulation::PreparedItemContract;
use bace_types::EntityId;
pub(super) fn prepare(w: &WeenieV1, actor: EntityId) -> Option<PreparedItemContract> {
    if w.weenie_type != 38 || w.weenie_id == 0 {
        return None;
    }
    let p = &w.properties;
    let int = |key| p.ints.iter().find(|i| i.id == key).map(|i| i.value);
    let group = u16::try_from(int(280)?).ok()?;
    let seconds = p.floats.iter().find(|v| v.id == 167)?.value;
    let contract = u32::try_from(int(349)?).ok()?;
    if int(16) != Some(8)
        || int(119) == Some(0)
        || int(11) != Some(1)
        || int(12) != Some(1)
        || p.instance_ids.iter().any(|v| v.id == 16 && v.value != 0)
        || contract == 0
        || !(1..0x8000).contains(&group)
        || seconds <= 0.
        || seconds > 86400.
        || !seconds.is_finite()
        || !super::direct_gem_activation(w, actor, Some(i32::from(group)))
    {
        return None;
    }
    let quest = match int(83).unwrap_or(2) {
        2 if p.emotes.is_empty()
            && int(17).is_none()
            && !p.bools.iter().any(|v| matches!(v.id, 63 | 108) && v.value)
            && !p.data_ids.iter().any(|v| matches!(v.id, 23 | 27 | 28 | 38))
            && !p.strings.iter().any(|v| v.id == 51)
            && p.strings.iter().any(|v| {
                v.id == 1
                    && !v.value.trim().is_empty()
                    && v.value.len() <= 256
                    && !v.value.contains('\0')
            }) =>
        {
            None
        }
        2048 => {
            let [row] = p.emotes.as_slice() else {
                return None;
            };
            let [add, stamp, delete] = row.actions.as_slice() else {
                return None;
            };
            let quest = stamp.message.as_ref()?;
            if row.category != 8
                || row.probability != 1.
                || row.quest.is_some()
                || row.style.is_some()
                || row.substyle.is_some()
                || row.min_health.is_some()
                || row.max_health.is_some()
                || row.vendor_type.is_some()
                || row.weenie_class_id.is_some()
                || row.actions.iter().any(|a| a.delay != 0.)
                || (add.r#type, stamp.r#type, delete.r#type) != (119, 22, 77)
                || u32::try_from(add.stat?).ok()? != contract
                || bace_quests::quest_key(quest).is_err()
            {
                return None;
            }
            Some(quest.clone())
        }
        _ => return None,
    };
    Some(PreparedItemContract {
        template: w.weenie_id,
        contract,
        quest,
        group,
        seconds,
    })
}

#[test]
#[ignore = "requires ACE-World 0.9.295"]
fn approved_attunement_activation_rows() {
    use bace_storage_codec::{PackKey, PackLookup};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    for (id, contract, name) in [
        (44293, 50, "SandMiniOne_CanEnter_0511"),
        (44294, 51, "SandMiniTwo_CanEnter_0511"),
        (44295, 52, "SandMiniThree_CanEnter_0511"),
        (44296, 53, "SandMiniFour_CanEnter_0511"),
        (51341, 296, "FrozenFortressLabAccess_0513"),
        (51370, 297, "FrozenFortressTestingGroundsAccess_0513"),
    ] {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing tablet or shard")
        };
        let mut source = bace_content_tools::decode(row.bytes()).unwrap();
        let plan = prepare(&source, EntityId(1)).unwrap_or_else(|| panic!("rejected {id}"));
        assert_eq!(
            (
                plan.contract,
                plan.quest.as_deref().unwrap(),
                plan.group,
                plan.seconds
            ),
            (contract, name, 100, 2.)
        );
        source.properties.emotes[0].actions.swap(0, 1);
        assert!(prepare(&source, EntityId(1)).is_none());
        source.properties.emotes[0].actions.swap(0, 1);
        source.properties.emotes[0].actions[0].stat = Some(1);
        assert!(prepare(&source, EntityId(1)).is_none());
    }
}

#[test]
fn direct_contract_gem_rejects_incomplete_or_mixed_programs() {
    use bace_content::Property;
    let mut source = WeenieV1 {
        schema_version: 1,
        weenie_id: 44142,
        class_name: "contract".into(),
        weenie_type: 38,
        last_modified: None,
        properties: Default::default(),
    };
    source.properties.ints = [(11, 1), (12, 1), (16, 8), (280, 100), (349, 49)]
        .map(|(id, value)| Property { id, value })
        .into();
    source
        .properties
        .floats
        .push(Property { id: 167, value: 2. });
    source.properties.strings.push(Property {
        id: 1,
        value: "Contract for Reign of Terror".into(),
    });
    source
        .properties
        .instance_ids
        .push(Property { id: 31, value: 1 });
    assert!(prepare(&source, EntityId(2)).is_none());
    let profile = prepare(&source, EntityId(1)).unwrap();
    assert_eq!((profile.contract, profile.quest), (49, None));
    for (id, value) in [(17, 1), (83, 2048), (119, 0), (369, 20)] {
        source.properties.ints.push(Property { id, value });
        assert!(prepare(&source, EntityId(1)).is_none());
        source.properties.ints.pop();
    }
    for id in [23, 27, 28, 38] {
        source.properties.data_ids.push(Property { id, value: 1 });
        assert!(prepare(&source, EntityId(1)).is_none());
        source.properties.data_ids.pop();
    }
    source.properties.bools.push(Property {
        id: 63,
        value: true,
    });
    assert!(prepare(&source, EntityId(1)).is_none());
    source.properties.bools.clear();
    source.properties.ints.pop();
    assert!(prepare(&source, EntityId(1)).is_none());
}

#[test]
#[ignore = "requires ACE-World 0.9.295 and approved portal DAT"]
fn approved_direct_contract_gems_match_portal_definitions() {
    use bace_storage_codec::{PackKey, PackLookup};
    use std::path::PathBuf;
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let dat = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let mut portal = bace_dat::DatArchive::open(dat.join("client_portal.dat")).unwrap();
    let table = bace_dat::ContractTable::decode(&portal.read(0x0e00_001d).unwrap()).unwrap();
    // Inclusive range of ordinary contract gems in the accepted source.
    let mut contracts = std::collections::BTreeSet::new();
    for id in 44142..=52304 {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            continue;
        };
        let source = bace_content_tools::decode(row.bytes()).unwrap();
        if source.weenie_type != 38 || !source.properties.emotes.is_empty() {
            continue;
        }
        let Some(property) = source.properties.ints.iter().find(|v| v.id == 349) else {
            continue;
        };
        let profile = prepare(&source, EntityId(1)).unwrap_or_else(|| panic!("rejected gem {id}"));
        assert_eq!(profile.contract, property.value as u32);
        assert_eq!(
            (profile.group, profile.seconds, profile.quest),
            (100, 2., None)
        );
        assert!(
            table.contracts.contains_key(&profile.contract),
            "missing contract for gem {id}"
        );
        assert!(contracts.insert(profile.contract));
    }
    assert_eq!(contracts.len(), 295);
}

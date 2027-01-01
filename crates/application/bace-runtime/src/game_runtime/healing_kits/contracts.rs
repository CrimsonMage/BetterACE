//! ACE WorldObject_Use.OnEmote, activation-only attunement tablets and shards.
//! No Gem.ActOnUse follows when the Use flag is absent.
use bace_content::WeenieV1;
use bace_inventory::{ActivationObject, ActivationRequirements};
use bace_simulation::PreparedItemContract;
pub(super) fn prepare(w: &WeenieV1) -> Option<PreparedItemContract> {
    if w.weenie_type != 38 || w.weenie_id == 0 {
        return None;
    }
    let p = &w.properties;
    let int = |key| p.ints.iter().find(|i| i.id == key).map(|i| i.value);
    let [row] = p.emotes.as_slice() else {
        return None;
    };
    let [add, stamp, delete] = row.actions.as_slice() else {
        return None;
    };
    let group = u16::try_from(int(280)?).ok()?;
    let seconds = p.floats.iter().find(|v| v.id == 167)?.value;
    let contract = u32::try_from(int(349)?).ok()?;
    let quest = stamp.message.as_ref()?;
    if int(16) != Some(8)
        || int(83) != Some(2048)
        || int(119) == Some(0)
        || int(11) != Some(1)
        || int(12) != Some(1)
        || p.instance_ids.iter().any(|v| v.id == 16 && v.value != 0)
        || row.category != 8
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
        || contract == 0
        || u32::try_from(add.stat?).ok()? != contract
        || bace_quests::quest_key(quest).is_err()
        || !(1..0x8000).contains(&group)
        || seconds <= 0.
        || seconds > 86400.
        || !seconds.is_finite()
        || crate::player_assets::prepare_item_activation_requirements(w).ok()?
            != (ActivationRequirements {
                object: ActivationObject::RestrictedOlthoi,
                cooldown: Some(i32::from(group)),
                ..Default::default()
            })
    {
        return None;
    }
    Some(PreparedItemContract {
        template: w.weenie_id,
        contract,
        quest: quest.clone(),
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
        let plan = prepare(&source).unwrap_or_else(|| panic!("rejected {id}"));
        assert_eq!(
            (plan.contract, plan.quest.as_str(), plan.group, plan.seconds),
            (contract, name, 100, 2.)
        );
        source.properties.emotes[0].actions.swap(0, 1);
        assert!(prepare(&source).is_none());
        source.properties.emotes[0].actions.swap(0, 1);
        source.properties.emotes[0].actions[0].stat = Some(1);
        assert!(prepare(&source).is_none());
    }
}

//! Immutable ACE Healer properties. The mutable charge and current Value come
//! from the accepted item; StructureUnitValue comes from the cached template.
use bace_content::WeenieV1;
use bace_entity::EntityVital;
use bace_simulation::{PreparedConsumable, PreparedHealingKit};

// PropertyAttribute2nd current vital IDs, as used by retail ItemExamineUI.cpp
// Appraisal_ShowBoostValues and ACE Food.BoostVital. Existing custom kits can
// still use the maximum-vital IDs accepted by Creature.GetCreatureVital.
fn vital(id: i32) -> Result<EntityVital, String> {
    match id {
        1 | 2 => Ok(EntityVital::Health),
        3 | 4 => Ok(EntityVital::Stamina),
        5 | 6 => Ok(EntityVital::Mana),
        _ => Err("unsupported BoosterEnum".into()),
    }
}

pub(in crate::game_runtime) fn profile(
    item: &WeenieV1,
    template: &WeenieV1,
) -> Result<PreparedHealingKit, String> {
    if !matches!(item.weenie_type, 18 | 28)
        || template.weenie_type != item.weenie_type
        || item.weenie_id != template.weenie_id
    {
        return Err("healing kit source identity".into());
    }
    let int = |source: &WeenieV1, id| {
        source
            .properties
            .ints
            .iter()
            .find(|property| property.id == id)
            .map(|property| property.value)
    };
    let unlimited_use = item
        .properties
        .bools
        .iter()
        .any(|property| property.id == 63 && property.value);
    let activation = Some(crate::player_assets::prepare_item_activation_requirements(
        item,
    )?);
    if item.weenie_type == 18 {
        let did = |id| {
            item.properties
                .data_ids
                .iter()
                .find(|p| p.id == id)
                .map_or(0, |p| p.value)
        };
        let sound = match did(23) {
            0 => 0x40,
            value => value,
        };
        let vital = int(item, 89).filter(|v| *v != 0).map(vital).transpose()?;
        if vital.is_none() && did(28) == 0 {
            return Err("no authored consumable effect".into());
        }
        let boost_value = match vital {
            Some(_) => int(item, 90).ok_or("missing consumable BoostValue")?,
            None => 0,
        };
        return Ok(PreparedHealingKit {
            vital,
            boost_value,
            consumable: Some(PreparedConsumable {
                sound,
                spell: None,
                scroll: None,
            }),
            healkit_mod: 1.0,
            unlimited_use,
            max_structure: None,
            template_value: None,
            activation,
        });
    }
    let vital = vital(int(item, 89).ok_or("missing healing BoosterEnum")?)?;
    let healkit_mod = item
        .properties
        .floats
        .iter()
        .find(|property| property.id == 100)
        .map(|property| property.value as f32)
        .ok_or("healing kit HealkitMod missing")?;
    if !healkit_mod.is_finite() || !(0.0..=1000.0).contains(&healkit_mod) {
        return Err("healing kit HealkitMod invalid".into());
    }
    let max_structure = int(template, 91)
        .map(|value| u32::try_from(value).map_err(|_| "negative template MaxStructure"))
        .transpose()?
        .or(Some(1));
    // WorldObject.StructureUnitValue clamps a negative cached-weenie quotient.
    let template_value = Some(int(template, 19).unwrap_or(0).max(0) as u32);
    if !unlimited_use && (max_structure == Some(0) || int(item, 92).is_none_or(|value| value <= 0))
    {
        return Err("depleted healing kit Structure".into());
    }
    Ok(PreparedHealingKit {
        vital: Some(vital),
        consumable: None,
        boost_value: int(item, 90).unwrap_or(0),
        healkit_mod,
        unlimited_use,
        max_structure,
        template_value,
        activation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::Property;

    #[test]
    fn ace_healer_source_properties_are_distinct_from_mutable_charges() {
        // ACE Healer.UsesLeft is PropertyInt.Structure (92), while
        // WorldObject.StructureUnitValue reads cached weenie Value (19) and
        // MaxStructure (91), so the latter must not come from the spent item.
        let mut template = WeenieV1 {
            schema_version: 1,
            weenie_id: 123,
            class_name: "kit".into(),
            weenie_type: 28,
            last_modified: None,
            properties: Default::default(),
        };
        template.properties.ints.extend([
            Property { id: 19, value: 100 },
            Property { id: 91, value: 3 },
        ]);
        let mut item = template.clone();
        item.properties.ints.extend([
            Property { id: 89, value: 2 },
            Property { id: 90, value: 20 },
            Property { id: 92, value: 1 },
        ]);
        item.properties
            .ints
            .iter_mut()
            .find(|p| p.id == 19)
            .unwrap()
            .value = 34;
        item.properties.floats.push(Property {
            id: 100,
            value: 1.3,
        });
        let p = profile(&item, &template).unwrap();
        assert_eq!(p.vital, Some(EntityVital::Health));
        assert_eq!(p.boost_value, 20);
        assert_eq!(p.max_structure, Some(3));
        assert_eq!(p.template_value, Some(100));
        assert!(!p.unlimited_use);
        assert!(p.activation.is_some());
    }
}

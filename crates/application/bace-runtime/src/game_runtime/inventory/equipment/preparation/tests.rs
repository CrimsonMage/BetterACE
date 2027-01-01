use super::*;
use bace_content::{Property, WeenieV1};
use bace_storage_codec::EntitySaveV1;

fn evidence(mana: i32) -> Evidence {
    let mut state = WeenieV1 {
        schema_version: 1,
        weenie_id: 12748,
        class_name: "checked_equipment".into(),
        weenie_type: 35,
        last_modified: None,
        properties: Default::default(),
    };
    state.properties.ints.push(Property {
        id: 107,
        value: mana,
    });
    Evidence {
        avatar: AvatarKey {
            generation: 1,
            portal_sha256: "fixture".into(),
            setup: 1,
            motions: 2,
            maneuvers: 3,
            scale_bits: 1.0f32.to_bits(),
        },
        clothing_base: Some(4),
        items: vec![ItemSaveV4 {
            previous: ItemSaveV3 {
                previous: ItemSaveV2 {
                    entity: EntitySaveV1 {
                        object_id: 0x80000001,
                        template_revision: 1,
                        mutation_revision: 1,
                        state,
                    },
                    placement: ItemPlacementV2::Contained {
                        container: 0x50000001,
                        slot: 0,
                        equipped: 0,
                        pack_slot: false,
                    },
                },
                enchantments: vec![],
            },
            construction: None,
        }],
        experience: vec![],
        stance: None,
    }
}

fn prepared() -> PreparedEquipmentEffectInputs {
    PreparedEquipmentEffectInputs {
        actor: EntityId(0x50000001),
        before_revision: 2,
        items: vec![],
    }
}

#[test]
fn an_age_only_revision_restamps_unchanged_cold_inputs() {
    let old = evidence(40);
    let mut prepared = prepared();
    assert!(old.restamp(&evidence(40), 3, &mut prepared));
    assert_eq!(prepared.before_revision, 3);
}

#[test]
fn changed_item_mana_or_revision_requires_rebuilding_cold_inputs() {
    let old = evidence(40);
    let mut prepared = prepared();
    assert!(!old.restamp(&evidence(39), 3, &mut prepared));
    let mut changed = evidence(40);
    changed.items[0].entity.mutation_revision += 1;
    assert!(!old.restamp(&changed, 3, &mut prepared));
    assert_eq!(prepared.before_revision, 2);
}

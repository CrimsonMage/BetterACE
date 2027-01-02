use bace_content::{Property, WeenieV1};
use bace_inventory::ItemPlace;
use bace_runtime::stack_factory::prepare_split_stack;
use bace_types::EntityId;

#[test]
fn fresh_stack_matches_compiled_pinned_ace_defaults_and_set_stack_size() {
    for line in include_str!("../../../gameplay/bace-inventory/tests/fixtures/split_factory.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let values: Vec<Option<i32>> = line.split(',').map(|v| v.parse().ok()).collect();
        let mut template = WeenieV1 {
            schema_version: 1,
            weenie_id: 100,
            class_name: "split_template".into(),
            weenie_type: 51,
            last_modified: None,
            properties: Default::default(),
        };
        for (index, id) in [12, 11, 19, 5, 13, 15].into_iter().enumerate() {
            if let Some(value) = values[index] {
                template.properties.ints.push(Property { id, value });
            }
        }
        template.properties.ints.sort_by_key(|p| p.id);
        let prepared = prepare_split_stack(
            &template,
            1,
            EntityId(0x80000001),
            3,
            ItemPlace::World,
            true,
        )
        .unwrap();
        assert_eq!(
            prepared.item.unit_burden,
            values[6].unwrap() as u32,
            "{line}"
        );
        assert_eq!(
            prepared.item.unit_value,
            values[7].unwrap() as u32,
            "{line}"
        );
        for (index, id) in [(8, 12), (9, 5), (10, 19)] {
            assert_eq!(
                prepared
                    .frozen
                    .entity
                    .state
                    .properties
                    .ints
                    .iter()
                    .find(|p| p.id == id)
                    .unwrap()
                    .value,
                values[index].unwrap(),
                "{line}"
            );
        }
        assert!(prepared.frozen.enchantments.is_empty());
        assert_eq!(prepared.frozen.persisted_version, 0);
        assert_eq!(prepared.item.place, ItemPlace::World);
    }
}

#[test]
fn partial_stack_retains_instance_bindings_and_only_merges_like_qualities() {
    use bace_gameplay_api::{ActionContext, InventoryRequest, SessionId};
    use bace_inventory::{
        InventoryAuthority, InventoryContainer, InventoryView, propose_inventory,
    };
    use bace_runtime::inventory_service::{SplitPreparationInput, prepare_split_request};
    use bace_types::AccountId;
    let actor = EntityId(0x50000001);
    let container = InventoryContainer {
        id: actor,
        revision: 1,
        root_owner: Some(actor),
        slots: 10,
        pack_slots: 2,
        burden_limit: 1000,
        accessible: true,
        open: false,
        generation: 0,
    };
    let mut template = WeenieV1 {
        schema_version: 1,
        weenie_id: 100,
        class_name: "arrows".into(),
        weenie_type: 51,
        last_modified: None,
        properties: Default::default(),
    };
    template
        .properties
        .ints
        .push(Property { id: 11, value: 100 });
    let prepare = |slot: u32, attuned: i32, bonded: i32| {
        let mut source = template.clone();
        source.properties.ints.extend([
            Property { id: 12, value: 10 },
            Property {
                id: 33,
                value: bonded,
            },
            Property {
                id: 98,
                value: 1_700_000_000,
            },
            Property {
                id: 114,
                value: attuned,
            },
            Property {
                id: 267,
                value: 3600,
            },
            Property { id: 268, value: 42 },
        ]);
        source.properties.strings.push(Property {
            id: 16,
            value: "instance-only inscription".into(),
        });
        source.properties.strings.push(Property {
            id: 25,
            value: "Maker".into(),
        });
        source
            .properties
            .instance_ids
            .extend([17, 31, 38].map(|id| Property { id, value: actor.0 }));
        let id = EntityId(0x80000010 + slot);
        let authority = InventoryAuthority {
            actor,
            busy: false,
            in_range: true,
            clear_path: true,
            geometry_ready: true,
            drop_validated: false,
            source_view: None,
            destination_view: None,
            new_item: Some(id),
        };
        let (_, prepared) = prepare_split_request(SplitPreparationInput {
            context: ActionContext {
                actor,
                account: AccountId(1),
                session: SessionId(1),
                sequence: 1,
            },
            request: InventoryRequest::SplitToContainer {
                item: EntityId(0x80000001),
                container: actor,
                placement: slot as i32,
                amount: 3,
            },
            authority,
            template: &template,
            template_revision: 2,
            fresh_id: id,
            source: &source,
            source_vendor: false,
            destination_corpse: false,
            wield_requirements_met: false,
            drop: None,
        })
        .unwrap();
        let frozen = &prepared.frozen.entity.state.properties;
        assert_eq!(
            frozen.strings,
            [Property {
                id: 25,
                value: "Maker".into()
            }]
        );
        assert_eq!(frozen.instance_ids, source.properties.instance_ids);
        assert!(!frozen.ints.iter().any(|p| p.id == 268));
        assert_eq!(prepared.item.attuned, attuned >= 1);
        for (id, value) in [
            (33, bonded),
            (114, attuned),
            (12, 3),
            (98, 1_700_000_000),
            (267, 3600),
        ] {
            assert!(frozen.ints.iter().any(|p| p.id == id && p.value == value));
        }
        (authority, prepared.item)
    };
    let (mut authority, source) = prepare(0, 2, 1);
    authority.new_item = None;
    for (level, bonded, compatible) in [
        (2, 1, true),
        (2, 0, false),
        (2, -2, false),
        (2, -1, false),
        (1, 1, false),
        (0, 1, false),
    ] {
        let (_, target) = prepare(1, level, bonded);
        assert_eq!(source.stack_key == target.stack_key, compatible);
        let request = InventoryRequest::Merge {
            source: source.id,
            target: target.id,
            amount: 1,
        };
        let items = [source.clone(), target];
        let result = propose_inventory(
            request,
            authority,
            InventoryView {
                items: &items,
                containers: &[container],
            },
        );
        assert_eq!(result.is_ok(), compatible, "{level} {bonded} {result:?}");
    }
}

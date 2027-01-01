use super::*;
use bace_inventory::{InventoryItem, ItemChange, ItemPlace};

fn item(id: u32, stack: u32, equipped: u32) -> InventoryItem {
    InventoryItem {
        structure: None,
        id: EntityId(id),
        revision: 1,
        template: 100,
        stack_key: 100,
        place: ItemPlace::Contained {
            container: EntityId(0x5000_0001),
            slot: 0,
            equipped,
        },
        stack,
        maximum_stack: 100,
        unit_burden: 1,
        unit_value: 1,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 0x200000,
        incompatible_wield: 0,
        wield_requirements_met: true,
    }
}

#[test]
fn split_to_wield_publication_selects_only_the_exact_fresh_proposal_row() {
    let source = EntityId(0x8000_0001);
    let fresh = EntityId(0x8000_0002);
    let request = bace_gameplay_api::InventoryRequest::SplitToWield {
        item: source,
        location: 0x200000,
        amount: 2,
    };
    let before = item(source.0, 10, 0);
    let changes = [
        ItemChange {
            before: Some(before.clone()),
            after: item(source.0, 8, 0),
        },
        ItemChange {
            before: None,
            after: item(fresh.0, 2, 0x200000),
        },
    ];
    assert_eq!(
        equipment_focus_item(source, request, Some(fresh), &changes).unwrap(),
        fresh
    );
    assert!(equipment_focus_item(source, request, None, &changes).is_err());
    assert!(equipment_focus_item(source, request, Some(source), &changes).is_err());
    assert!(equipment_focus_item(source, request, Some(EntityId(0x8000_0003)), &changes).is_err());
    assert!(equipment_focus_item(fresh, request, Some(fresh), &changes).is_err());
    let duplicate_fresh = [
        changes[0].clone(),
        changes[1].clone(),
        ItemChange {
            before: None,
            after: item(0x8000_0003, 1, 0x200000),
        },
    ];
    assert!(equipment_focus_item(source, request, Some(fresh), &duplicate_fresh).is_err());
}

#[test]
fn ordinary_equipment_publication_keeps_the_source_identity() {
    let source = EntityId(0x8000_0001);
    let changes = [ItemChange {
        before: Some(item(source.0, 1, 0)),
        after: item(source.0, 1, 0x200000),
    }];
    let request = bace_gameplay_api::InventoryRequest::Equip {
        item: source,
        location: 0x200000,
    };
    assert_eq!(
        equipment_focus_item(source, request, None, &changes).unwrap(),
        source
    );
    assert!(equipment_focus_item(source, request, Some(EntityId(0x8000_0002)), &changes).is_err());
    assert!(equipment_focus_item(EntityId(0x8000_0002), request, None, &changes).is_err());
    assert!(equipment_focus_item(source, request, None, &[]).is_err());
}

#[test]
fn force_motion_has_exact_ace_forward_state_and_no_action_sequence() {
    use bace_replication::Sequences;
    use bace_simulation::InventoryMotion;
    // ACE Entity.Motion.SetForwardCommand and InterpretedMotionState.Write
    // write one ushort, forward flag 2, no speed or action sequence.
    for (command, low) in [(0x4100_0013, 0x13), (0x4100_0003, 3), (0x1300_0090, 0x90)] {
        let mut props = Sequences::new(8).unwrap();
        let mut limits = output::batch_limits(1024);
        let motion = InventoryMotion {
            actor: EntityId(0x5000_0042),
            style: 0x8000_003d,
            command: Some(command),
        };
        let mut tiny = limits;
        tiny.max_bytes = 27;
        assert!(project_force_motion(motion, &mut props, &mut tiny).is_err());
        let output = project_force_motion(motion, &mut props, &mut limits).unwrap();
        assert_eq!(output.queue, 10);
        assert_eq!(
            output.bytes,
            [
                0x4c, 0xf7, 0, 0, 0x42, 0, 0, 0x50, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0x3d, 0, 2, 0, 0,
                0, low, 0, 0, 0
            ]
        );
        assert_eq!(props.current(SequenceKind::Motion, 0), 1);
        assert_eq!(props.current(SequenceKind::ObjectMovement, 0), 1);
    }
}

#[test]
fn equipment_force_motion_rejects_partial_delayed_or_unsafe_chains() {
    use bace_content::{Emote, EmoteAction, WeenieV1};
    use bace_emotes::{ItemTrigger::*, NativeProgram};
    let mut source = WeenieV1 {
        schema_version: 1,
        weenie_id: 22255,
        class_name: "fixture".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    let sit = EmoteAction {
        r#type: 52,
        extent: 1.,
        motion: Some(0x4100_0013),
        ..Default::default()
    };
    source.properties.emotes.push(Emote {
        category: 25,
        probability: 1.,
        actions: vec![sit.clone()],
        ..Default::default()
    });
    let motion = |s: &WeenieV1| NativeProgram::equipment_motion(s, Wield);
    assert_eq!(motion(&source), Some(0x4100_0013));
    assert_eq!(NativeProgram::equipment_motion(&source, Unwield), None);
    source.properties.emotes[0].actions.push(sit.clone());
    assert_eq!(motion(&source), None);
    source.properties.emotes[0].actions = vec![EmoteAction {
        delay: 1.,
        ..sit.clone()
    }];
    assert_eq!(motion(&source), None);
    source.properties.emotes[0].actions = vec![EmoteAction {
        motion: Some(0x4400_0007),
        ..sit.clone()
    }];
    assert_eq!(motion(&source), None);
    source.properties.emotes[0].actions = vec![sit];
    source.properties.emotes[0].probability = 0.5;
    assert_eq!(motion(&source), None);
    source.properties.emotes[0].probability = 1.;
    source.properties.emotes[0].style = Some(123);
    assert_eq!(motion(&source), None);
}

// ACE 47edade3 Creature_Equipment.cs:471–485 and CombatMode.cs. The
// remainder of a partial arrow gift stays attached only in missile stance.
#[test]
fn partial_ammunition_gift_keeps_the_launcher_child_until_stance_changes() {
    let source = |weenie_type| bace_content::WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "equipment".into(),
        weenie_type,
        last_modified: None,
        properties: Default::default(),
    };
    let bow = source(3);
    let arrow = source(4);
    let gear = [(1, &bow, 0x0040_0000), (2, &arrow, 0x0080_0000)];
    for (captured, accepted, expected) in [(4, None, true), (4, Some(1), false), (1, None, false)] {
        let (_, attachments) = crate::player_entry::prepare_entry_attachments(
            0x5000_0001,
            &gear,
            missile_attachments(Some(captured), accepted),
        )
        .unwrap();
        assert_eq!(attachments[1].parent.is_some(), expected);
    }
}

use super::*;
use bace_content::{Emote, EmoteAction};
use bace_emotes::{NativeLimits, NativeProgram, NativeTrigger};
use bace_inventory::{InventoryItem, ItemPlace};

fn ready_ceremony(main_slots: u32) -> (Kernel, CharacterBinding, EntityId) {
    let source = EntityId(8);
    let (mut kernel, mut input) = fixture_with_world(|world, geometry| {
        let shape = CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0., 0., 0.5),
                radius: 0.5,
            }],
            0.,
            0.,
        )
        .unwrap();
        world
            .insert(Actor {
                id: source,
                cell: CellId(0x100),
                body: Body::spawn_authored_stationary_geometry(
                    geometry,
                    GeometrySpawn {
                        cell: 0x100,
                        position: Vec3::new(0., 2., 0.),
                        shape: Arc::new(shape),
                        capabilities: bace_motion::Capabilities {
                            speed: 0.,
                            jump_impulse: 0.,
                        },
                        heading: 0.,
                        maximum_turn_rate: 0.,
                    },
                )
                .unwrap(),
            })
            .unwrap();
    });
    let binding = input.binding;
    input.containers[0].slots = main_slots;
    let services = input.state.character.native_services.as_mut().unwrap();
    services.level = 275;
    services.total_experience = 1_000_000;
    input.state.character.progression = input
        .state
        .character
        .progression
        .with_training(Arc::new(SkillTrainingRules::new(&[]).unwrap()), 1, &[])
        .unwrap();
    for (id, value) in ENLIGHTENMENT_AURAS
        .into_iter()
        .enumerate()
        .map(|(index, id)| (id, if index == 0 { 5 } else { 6 }))
        .chain([(287, 1001)])
    {
        let edit = input
            .properties
            .propose(PropertyFamily::Int, id, Some(PropertyValue::Int(value)))
            .unwrap();
        input.properties.adopt(edit).unwrap();
    }
    kernel
        .configure_npc_services_with_quests(
            Arc::new(bace_random::RandomRoot::new([2; 32], 1).unwrap()),
            1_767_225_600,
            vec![],
        )
        .unwrap();
    kernel
        .admit_player(input)
        .unwrap_or_else(|(error, _)| panic!("{error:?}"));
    kernel.character_entered(binding).unwrap();
    kernel
        .register_native_npc(
            source,
            Arc::new(
                NativeProgram::prepare(
                    vec![Emote {
                        category: 7,
                        probability: 1.,
                        actions: vec![EmoteAction {
                            r#type: 9001,
                            amount: Some(1),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    NativeLimits::default(),
                )
                .unwrap(),
            ),
            3.,
        )
        .unwrap();
    (kernel, binding, source)
}

fn invoke(kernel: &mut Kernel, binding: CharacterBinding, source: EntityId) {
    kernel
        .start_npc_emote(
            source,
            Some(binding.actor),
            NativeTrigger {
                category: 7,
                ..Default::default()
            },
            [7; 16],
            90,
            false,
        )
        .unwrap();
    kernel.step().unwrap();
}

#[test]
fn native_enlightenment_needs_the_exact_certificate_and_ceremony_receipt() {
    let (mut kernel, binding, source) = ready_ceremony(30);
    let actor = binding.actor;
    invoke(&mut kernel, binding, source);
    let ceremony = kernel.take_npc_proposal().expect("eligible ceremony");
    kernel.detach_npc_service(&ceremony, 0.).unwrap();
    let certificate = EntityId(0x8000_0400);
    kernel
        .enqueue(Command::NpcService(Box::new(NpcServiceCommand {
            correlation: 91,
            action: NpcServiceAction::PrepareInventoryBatch {
                proposal: ceremony,
                items: vec![pack_item(actor, certificate, ENLIGHTENMENT_CERTIFICATE)],
                containers: vec![],
                enlightenment_credits: Some(50),
            },
        })))
        .unwrap();
    kernel.step().unwrap();
    let outcome = kernel.take_npc_service_outcome().unwrap();
    let Ok(NpcServiceResult::Inventory(ticket)) = &outcome.result else {
        panic!("ceremony preparation failed: {:?}", outcome.result)
    };
    assert!(kernel.inventory_item(certificate).is_none());
    assert_eq!(
        ticket
            .enlightenment
            .as_ref()
            .unwrap()
            .services
            .enlightenment,
        1
    );
    assert!(kernel.world().has_reserved_vitals(actor));
    let mut receipt = InventoryReceipt {
        operation: ticket.inventory.operation,
        revisions: vec![(certificate, 2)],
    };
    assert!(
        kernel
            .confirm_npc_inventory_committed(ticket, &receipt)
            .is_err()
    );
    assert!(kernel.inventory_item(certificate).is_none());
    receipt.revisions[0].1 = 1;
    kernel
        .confirm_npc_inventory_committed(ticket, &receipt)
        .unwrap();
    assert_eq!(
        kernel.inventory_item(certificate).unwrap().template,
        ENLIGHTENMENT_CERTIFICATE
    );
    assert!(!kernel.world().has_reserved_vitals(actor));
    let character = kernel.read_player_snapshot(binding).unwrap();
    let services = character.character().native_services().unwrap();
    assert_eq!(
        (
            services.level,
            services.total_experience,
            services.enlightenment
        ),
        (1, 0, 1)
    );
    assert!(services.titles.contains(&ENLIGHTENMENT_TITLES[0]));
    assert_eq!(
        character
            .character()
            .progression()
            .available_skill_credits(),
        Some(50)
    );
    assert!(
        kernel
            .npc_quest(actor, "EnlightenedCelestialHandMaster")
            .is_some()
    );
    assert!(
        kernel
            .confirm_npc_inventory_committed(ticket, &receipt)
            .is_err()
    );
}

#[test]
fn full_pack_rejects_native_enlightenment_before_any_reward_or_reset() {
    let (mut kernel, binding, source) = ready_ceremony(1);
    let actor = binding.actor;
    let item = EntityId(0x8000_0401);
    kernel
        .register_inventory_item(pack_item(actor, item, 1_000))
        .unwrap();
    assert_eq!(kernel.inventory_free_slots(actor, false), Ok(0));
    assert!(kernel.inventory_free_slots(actor, true).unwrap() > 0);
    invoke(&mut kernel, binding, source);

    let notification = kernel
        .take_npc_notification()
        .expect("private pack-space error");
    assert_eq!(notification.context.target, Some(actor));
    assert!(matches!(
        notification.operation,
        NpcOperation::Text { kind: NpcTextKind::Direct, text, .. }
            if text == "You must have at least 25 free inventory slots in your main pack for enlightenment."
    ));
    assert!(kernel.take_npc_proposal().is_none());
    assert!(kernel.take_inventory_proposal().is_none());
    assert_eq!(kernel.inventory_count(actor, ENLIGHTENMENT_CERTIFICATE), 0);
    assert!(!kernel.world().has_reserved_vitals(actor));
    let character = kernel.read_player_snapshot(binding).unwrap();
    let services = character.character().native_services().unwrap();
    assert_eq!(
        (
            services.level,
            services.total_experience,
            services.enlightenment
        ),
        (275, 1_000_000, 0)
    );
    assert_eq!(kernel.inventory_item(item).unwrap().stack, 1);
}

fn pack_item(actor: EntityId, id: EntityId, template: u32) -> InventoryItem {
    InventoryItem {
        structure: None,
        id,
        revision: 1,
        template,
        stack_key: 1,
        place: ItemPlace::Contained {
            container: actor,
            slot: 0,
            equipped: 0,
        },
        stack: 1,
        maximum_stack: 1,
        unit_burden: 1,
        unit_value: 0,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 0,
        incompatible_wield: 0,
        wield_requirements_met: true,
    }
}

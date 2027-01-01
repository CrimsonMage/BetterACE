//! Pinned AdminCommands.HandleRegen must select the admitted generator and
//! request a replacement immediately, even when its ordinary timer is later.
use super::*;
use bace_gameplay_api::generators::*;

#[test]
fn envoy_regen_retires_the_existing_member_and_requests_one_replacement() {
    let mut k = kernel(32);
    k.register_staff(registration(false)).unwrap();
    k.configure_generators(
        Arc::new(bace_random::RandomRoot::new([9; 32], 1).unwrap()),
        1_000,
        true,
    )
    .unwrap();
    let target = EntityId(2);
    let identity = GeneratorIdentity {
        entity: target,
        incarnation: 1,
        content_revision: 1,
        random_identity: [1; 16],
    };
    k.register_generator(Arc::new(GeneratorDefinition {
        activation_response: 2,
        identity,
        profiles: vec![GeneratorProfile {
            id: 0,
            probability: -1.,
            weenie_class_id: 100,
            delay: None,
            init_create: 1,
            max_create: 1,
            when_create: 1,
            where_create: 0,
            stack_size: None,
            palette_id: None,
            shade: None,
            position: Default::default(),
        }],
        location: GeneratorLocation {
            cell: 1,
            origin: [0., 5., 0.5],
            rotation: [0., 0., 0., 1.],
        },
        kind: GeneratorKind::Object,
        initial_count: 1,
        maximum_count: 1,
        regeneration_interval: 600.,
        initial_delay: 600.,
        regeneration_timestamp: 0.,
        time_type: GeneratorTimeType::Undefined,
        event: None,
        start_time: 0,
        end_time: 0,
        disabled: false,
        automatic_destruction: false,
        parent: None,
        destruction: GeneratorDestruction::Destroy,
        end_destruction: GeneratorDestruction::Destroy,
        rotation_type: GeneratorRotationType::Undefined,
        use_rotation_offset: true,
        radius: 0.,
        vendor_shop_uses_generator: false,
    }))
    .unwrap();
    k.supply_generator_id(EntityId(0x8000_0014)).unwrap();
    k.step().unwrap();
    let first = k.take_generator_request().expect("initial spawn");
    let member = GeneratorSpawnMember {
        entity: first.entities[0],
        contribution: 1,
    };
    k.confirm_generator_spawn(GeneratorSpawnReceipt {
        key: first.intent.key,
        result: GeneratorSpawnResult::Completed {
            members: vec![member],
            materialized: true,
            failed_placements: 0,
        },
    })
    .unwrap();
    k.supply_generator_id(EntityId(0x8000_0015)).unwrap();
    k.step().unwrap();
    assert!(k.take_generator_request().is_none());
    assert_eq!(
        k.staff_regenerate(context(1), target, false),
        Err(StaffError::NotAuthorized)
    );
    assert!(k.take_generator_lifecycle().is_none());
    let mut envoy = registration(false);
    envoy.privileges = StaffPrivileges {
        account_access: 3,
        envoy: true,
        ..Default::default()
    };
    k.refresh_staff(envoy).unwrap();
    k.staff_regenerate(context(2), target, false).unwrap();
    assert!(
        matches!(k.take_generator_lifecycle(),Some(GeneratorLifecycleEffect::DestroyMember{generator,member:retired,..}) if generator==identity && retired==member)
    );
    k.step().unwrap();
    let request = k.take_generator_request().expect("immediate replacement");
    assert_eq!(request.intent.key.generator, identity);
    assert_eq!(request.intent.profile.weenie_class_id, 100);
    assert_ne!(request.intent.key, first.intent.key);
    assert_eq!(request.entities, vec![EntityId(0x8000_0015)]);
    assert_eq!(
        k.staff_regenerate(context(3), target, false),
        Err(StaffError::Busy)
    );
    assert!(k.take_generator_request().is_none());
}

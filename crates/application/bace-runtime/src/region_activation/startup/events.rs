//! Official ACE 47edade3 EventManager + WorldObject_Generators.cs.
//! Pack -> startup -> actual simulation generator request. No asset I/O in ticks.
use super::*;
use bace_content::{EventRowV1, Generator, Property, WeenieV1, WorldRecordV1};
use bace_gameplay_api::{
    GeneratorIdentity, GeneratorLocation, GeneratorSpawnReceipt, GeneratorSpawnResult,
};
use bace_simulation::Kernel;
use bace_storage_codec::{PackManifest, PackRecord, compile_pack};
use bace_types::EntityId;

fn event(state: i32) -> EventRowV1 {
    EventRowV1 {
        id: 1,
        name: "Winter".into(),
        start_time: -1,
        end_time: -1,
        state,
        last_modified: "2000-01-01 00:00:00".into(),
    }
}
fn reopened(row: EventRowV1) -> Result<Vec<EventRowV1>, String> {
    let dir = tempfile::tempdir().unwrap();
    let base = compile_pack(
        dir.path(),
        [Ok(PackRecord {
            key: PackKey {
                namespace: 18,
                id: 1,
            },
            schema: 1,
            value: Some(
                bace_content_tools::compile_world_record(&WorldRecordV1::Event(row)).unwrap(),
            ),
        })],
        Default::default(),
    )
    .unwrap();
    let manifest = PackManifest {
        version: 1,
        generation: 1,
        base,
        deltas: vec![],
    };
    let pack = manifest.open(dir.path(), Default::default()).unwrap();
    load_event_definitions(&pack)
}
fn owner(events: Vec<EventRowV1>, pk: bool) -> Result<Kernel, bace_gameplay_api::NpcFailure> {
    let mut k = Kernel::new(bace_world::World::default(), 16).unwrap();
    let root = Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap());
    k.configure_npc_services_with_catalogs(root.clone(), 1000, vec![], events, pk)?;
    k.configure_generators(root, 1000, true).unwrap();
    Ok(k)
}
fn install(k: &mut Kernel, time: i32, name: &str) {
    let mut w = WeenieV1 {
        schema_version: 1,
        weenie_id: 123,
        class_name: "fixture".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    w.properties.ints = [
        (81, 1),
        (82, 1),
        (142, time),
        (143, 1001),
        (144, 1005),
        (145, 2),
    ]
    .map(|(id, value)| Property { id, value })
    .into();
    w.properties.strings.push(Property {
        id: 34,
        value: name.to_owned(),
    });
    w.properties.generators.push(Generator {
        probability: -1.,
        weenie_class_id: 10,
        init_create: 1,
        max_create: 1,
        when_create: 1,
        ..Default::default()
    });
    let prepared = crate::generator_preparation::prepare_generator(
        &w,
        GeneratorIdentity {
            entity: EntityId(1),
            incarnation: 1,
            content_revision: 1,
            random_identity: [1; 16],
        },
        GeneratorLocation {
            cell: 0x1010001,
            origin: [0.; 3],
            rotation: [0., 0., 0., 1.],
        },
        &[],
        Default::default(),
    )
    .unwrap();
    k.register_generator(prepared).unwrap();
    k.supply_generator_id(EntityId(0x8000_0001)).unwrap();
}
#[test]
fn event_generator_startup_observes_ace_states_availability_and_pk_world() {
    for (name, state, pk, spawns) in [
        ("Winter", 0, false, false),
        ("Winter", 1, false, false),
        ("Winter", 2, false, false),
        ("Winter", 3, false, false),
        ("wINter@comment", 4, false, true),
        // CheckEventStatus leaves a missing event's authored disabled flag alone.
        ("Missing", 3, false, true),
        ("EventIsPKWorld", 3, false, false),
        ("EventIsPKWorld", 3, true, true),
        ("EventIsPKWorld", 2, true, false),
    ] {
        let mut row = event(state);
        if name == "EventIsPKWorld" {
            row.name = name.into();
        }
        let events = reopened(row.clone()).unwrap();
        assert_eq!(events, [row]);
        let mut k = owner(events, pk).unwrap();
        install(&mut k, 3, name);
        k.step().unwrap();
        assert_eq!(
            k.take_generator_request().is_some(),
            spawns,
            "{name}/{state}/{pk}"
        );
    }
}
#[test]
fn event_generator_types_use_pinned_property_ids_and_explicit_clock() {
    // Undef, RealTime (before start), Defined (no ACE status logic), Event, Night, Day.
    for (time, spawns) in [
        (0, true),
        (1, false),
        (2, true),
        (3, false),
        (4, false),
        (5, true),
    ] {
        let mut k = owner(vec![event(3)], false).unwrap();
        install(&mut k, time, "Winter");
        k.step().unwrap();
        assert_eq!(
            k.take_generator_request().is_some(),
            spawns,
            "time type {time}"
        );
    }
}
#[test]
fn event_generator_stages_strict_schedule_and_preserves_issued_birth_on_end() {
    let mut scheduled = event(3);
    scheduled.start_time = 1000;
    scheduled.end_time = 1010;
    let mut k = owner(reopened(scheduled).unwrap(), false).unwrap();
    install(&mut k, 3, "Winter");
    // At second 1000 the start is not yet strictly past. At tick 150 it is
    // staged, at 300 (still exactly end time) the transition takes effect.
    for _ in 0..300 {
        k.step().unwrap();
        assert!(k.take_generator_request().is_none());
    }
    k.step().unwrap();
    let issued = k.take_generator_request().expect("staged start");
    for _ in 0..300 {
        k.step().unwrap();
    }
    // At tick 600 the staged shutdown must not orphan already issued cold work.
    k.confirm_generator_spawn(GeneratorSpawnReceipt {
        key: issued.intent.key,
        result: GeneratorSpawnResult::Completed {
            members: vec![],
            materialized: true,
            failed_placements: 1,
        },
    })
    .unwrap();
    k.step().unwrap();
    assert!(k.take_generator_request().is_none());
}
#[test]
fn event_generator_startup_rejects_mismatched_identity_and_invalid_state() {
    let mut invalid = event(4);
    invalid.id = 2;
    assert!(reopened(invalid).is_err());
    assert!(owner(reopened(event(5)).unwrap(), false).is_err());
    assert!(owner(vec![event(4), event(3)], false).is_err());
}
#[test]
#[ignore = "requires the complete accepted BACE_WORLD_MANIFEST"]
fn approved_event_generator_catalog_is_accepted_by_the_live_owner() {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let pack = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let events = load_event_definitions(&pack).unwrap();
    assert!(!events.is_empty());
    eprintln!("accepted {} events", events.len());
    owner(events, false).unwrap();
}

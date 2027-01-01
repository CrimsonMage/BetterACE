use super::*;

#[test]
fn nested_script_stays_bound_to_its_resident_region() {
    let (_dir, service, regions) = service();
    let actor = EntityId(0x8000_0100);
    let mut def = definition::definition();
    def.identity.incarnation = 2;
    let mut request = GeneratorHostRequest {
        intent: bace_gameplay_api::GeneratorSpawnIntent {
            key: GeneratorSpawnKey {
                generator: def.identity,
                profile_id: 0,
                occurrence: 3,
            },
            profile: def.profiles[0].clone(),
            destination: bace_gameplay_api::GeneratorDestination::Default(def.location),
            first_spawn: false,
            due_tick: 42,
            random_identity: [5; 16],
            random_key_version: 1,
        },
        entities: vec![actor],
        landblock: 0x0101,
        next_slots: None,
    };
    let mut source = template(10, true);
    source.properties.bools.push(bace_content::Property {
        id: 79,
        value: true,
    });
    let registration =
        publications::prepare_registration(&regions.region, &request, actor, &source)
            .unwrap()
            .unwrap();
    assert_eq!(registration.actor, actor);
    assert_eq!(registration.epoch, 1);
    assert_eq!(registration.landblock, 0x0101);
    assert_eq!(registration.script_identity().template, 10);
    assert_eq!(registration.content_hash, regions.region.source_manifest);
    assert_eq!(registration.source.authored.as_ref(), &source);
    request.landblock = 0x0102;
    assert!(publications::prepare_registration(&regions.region, &request, actor, &source).is_err());
    service.cold.shutdown().unwrap();
}

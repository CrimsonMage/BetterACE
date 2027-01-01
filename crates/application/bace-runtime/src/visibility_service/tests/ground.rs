use super::*;

#[test]
fn looting_preserves_live_and_restored_corpse_incarnations() {
    let id = EntityId(3);
    for (death, epoch, registered) in [(19, 1, 19), (1, 19, 1), (19, 3, 3)] {
        let mut service = VisibilityService::new(limits()).unwrap();
        service.bind(key(1), binding(1)).unwrap();
        service
            .register_object(registered, 1, 5, description(id.0), vec![])
            .unwrap();
        stage(&mut service, key(1), 5, &[id.0], 1.);
        acknowledge(&mut service, key(1));
        assert!(service.knows(key(1), id));
        assert!(service.corpse_incarnation(id, 31, 32).is_err());
        let incarnation = service.corpse_incarnation(id, death, epoch).unwrap();
        assert_eq!(incarnation, registered);
        service
            .register_object(incarnation, 2, 0, description(id.0), vec![])
            .unwrap();
        assert_eq!(
            service.register_object(incarnation, 1, 0, description(id.0), vec![]),
            Err(VisibilityServiceError::Stale)
        );
        stage(&mut service, key(1), 6, &[id.0], 1.);
        assert!(service.knows(key(1), id));
        let output = acknowledge(&mut service, key(1));
        assert_eq!(output.len(), 1);
        let mut message = Reader::new(&output[0]);
        assert_eq!(
            message.u32().unwrap(),
            opcode::GameMessageOpcode::UpdateObject.0
        );
        assert_eq!(message.u32().unwrap(), id.0);
    }
}

#[test]
fn pickup_before_first_visibility_read_retires_only_the_previous_dropper() {
    let mut service = VisibilityService::new(limits()).unwrap();
    for actor in [1, 2] {
        service.bind(key(actor), binding(actor.into())).unwrap();
    }
    let id = EntityId(3);
    let model = crate::visibility_assets::PreparedVisibilityObject {
        incarnation: 7,
        revision: 1,
        description: description(id.0),
        children: vec![],
    };
    service.register_drop(&model, EntityId(1), key(1)).unwrap();
    assert!(!service.knows(key(1), id));
    assert!(service.knows_ground_item(key(1), id));
    assert!(!service.knows_ground_item(key(2), id));
    service.retire_for_pickup(id, key(2)).unwrap();
    assert!(!service.knows_ground_item(key(1), id));
    assert_eq!(
        service.register_drop(&model, EntityId(2), key(2)),
        Err(VisibilityServiceError::Busy)
    );
    service.publish_retirement(key(1)).unwrap();
    assert_eq!(
        acknowledge(&mut service, key(1)),
        vec![
            ObjectControl::Delete {
                object_id: id.0,
                instance_sequence: 0,
            }
            .encode()
        ]
    );
    service.publish_retirement(key(2)).unwrap();
    assert!(acknowledge(&mut service, key(2)).is_empty());
    service.register_drop(&model, EntityId(2), key(2)).unwrap();
    service.retire_for_pickup(id, key(2)).unwrap();
    service.publish_retirement(key(2)).unwrap();
    assert!(acknowledge(&mut service, key(2)).is_empty());
}

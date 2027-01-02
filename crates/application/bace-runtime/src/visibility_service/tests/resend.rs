use super::*;

#[test]
fn objsend_replays_only_still_visible_roots_for_the_requesting_generation() {
    let mut service = VisibilityService::new(limits()).unwrap();
    for id in [1, 4] {
        service.bind(key(id), binding(id.into())).unwrap();
    }
    for id in [2, 3, 5] {
        let mut object = description(id);
        if id == 3 {
            Arc::make_mut(&mut object).game.item_type = 0x8000;
        }
        service.register_object(1, 1, 0, object, vec![]).unwrap();
    }
    for k in [key(1), key(4)] {
        stage(&mut service, k, 1, &[2, 3, 5], 1.);
        acknowledge(&mut service, k);
    }
    assert!(!service.request_object_resend(key(1), binding(4), false));
    assert!(service.request_object_resend(key(1), binding(1), true));
    stage(&mut service, key(4), 2, &[2, 3, 5], 1.);
    assert!(acknowledge(&mut service, key(4)).is_empty());
    stage(&mut service, key(1), 2, &[2, 3], 1.);
    assert!(service.knows(key(1), EntityId(5)));
    let replay = acknowledge(&mut service, key(1));
    let deleted = |id| {
        ObjectControl::Delete {
            object_id: id,
            instance_sequence: 0,
        }
        .encode()
    };
    assert_eq!(replay.len(), 2);
    assert_eq!(replay[0], deleted(2));
    assert_eq!(&replay[1][..8], &[0x45, 0xf7, 0, 0, 2, 0, 0, 0]);
    // An absent object remains known for the normal 25-second grace
    // interval. Neither resend form may redisclose it during that interval.
    assert!(service.knows(key(1), EntityId(5)));
    assert_eq!(service.known_object_template(key(1), EntityId(5)), None);
    assert_eq!(service.known_object_template(key(1), EntityId(2)), Some(1));
    stage(&mut service, key(1), 3, &[2, 3], 1.);
    assert!(acknowledge(&mut service, key(1)).is_empty());
    assert!(service.request_object_resend(key(1), binding(1), false));
    stage(&mut service, key(1), 4, &[2, 3], 1.);
    let replay = acknowledge(&mut service, key(1));
    assert_eq!(replay.len(), 4);
    assert_eq!(replay[0], deleted(2));
    assert_eq!(replay[2], deleted(3));
    stage(&mut service, key(1), 800, &[2, 3], 1.);
    assert_eq!(acknowledge(&mut service, key(1)), [deleted(5)]);
    assert!(!service.knows(key(1), EntityId(5)));
}

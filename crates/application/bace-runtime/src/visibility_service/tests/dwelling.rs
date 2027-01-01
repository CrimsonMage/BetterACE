use super::*;

#[test]
fn empty_hook_visibility_hides_then_republishes_on_an_observer_receipt() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service.bind(key(1), binding(1)).unwrap();
    let hook = EntityId(0x7020_0002);
    service
        .register_object(1, 1, 0, description(hook.0), vec![])
        .unwrap();
    service.set_hook_visible(hook, false);
    stage(&mut service, key(1), 1, &[hook.0], 1.);
    assert!(acknowledge(&mut service, key(1)).is_empty());
    assert!(!service.knows(key(1), hook));
    service.set_hook_visible(hook, true);
    stage(&mut service, key(1), 2, &[hook.0], 1.);
    assert!(!service.knows(key(1), hook));
    assert!(!acknowledge(&mut service, key(1)).is_empty());
    assert!(service.knows(key(1), hook));
    service.set_hook_visible(hook, false);
    for tick in [3, 3000] {
        stage(&mut service, key(1), tick, &[hook.0], 1.);
        acknowledge(&mut service, key(1));
    }
    assert!(!service.knows(key(1), hook));
    service.set_hook_visible(hook, true);
    stage(&mut service, key(1), 3001, &[hook.0], 1.);
    assert!(!acknowledge(&mut service, key(1)).is_empty());
    assert!(service.knows(key(1), hook));
}

#[test]
fn occupied_and_emptied_hook_publish_updates_under_the_same_guid() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service.bind(key(1), binding(1)).unwrap();
    let id = 0x7020_0002;
    let empty = description(id);
    service
        .register_object(1, 1, 0, empty.clone(), vec![])
        .unwrap();
    stage(&mut service, key(1), 1, &[id], 1.);
    acknowledge(&mut service, key(1));
    let mut full = empty.clone();
    Arc::make_mut(&mut full).game.name = "Round Shield".into();
    for (tick, model) in [(2, full), (3, empty)] {
        service.update_hook(model.clone()).unwrap();
        service.update_hook(model.clone()).unwrap();
        stage(&mut service, key(1), tick, &[id], 1.);
        let messages = acknowledge(&mut service, key(1));
        assert_eq!(messages.len(), 1);
        // ACE GameMessageUpdateObject, opcode followed by hooked object GUID.
        assert_eq!(&messages[0][..8], &[0xdb, 0xf7, 0, 0, 2, 0, 0x20, 0x70]);
        assert!(
            messages[0]
                .windows(model.game.name.len())
                .any(|b| b == model.game.name.as_bytes())
        );
        assert!(service.knows(key(1), EntityId(id)));
    }
}

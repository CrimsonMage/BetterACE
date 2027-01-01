use super::*;

#[test]
fn retirement_wave_preserves_fifo_and_allows_next_simulation_snapshot() {
    let mut service = VisibilityService::new(VisibilityLimits {
        objects: 64,
        ..limits()
    })
    .unwrap();
    let peer = key(1);
    service.bind(peer, binding(1)).unwrap();
    let victim = EntityId(2);
    let corpse = EntityId(3);
    service
        .register_object(1, 1, 19, description(victim.0), vec![])
        .unwrap();
    stage(&mut service, peer, 19, &[victim.0], 1.);
    acknowledge(&mut service, peer);
    // Distant, unseen objects carry a later timestamp. They must not advance
    // this observer's knowledge past the snapshot that exposes the corpse.
    for id in 10..30 {
        service.retire_object(EntityId(id), 600).unwrap();
    }
    service.retire_object(victim, 0).unwrap();
    service.retire_object(EntityId(31), 600).unwrap();
    let observer = service.observers.get_mut(&peer).unwrap();
    assert!(!observer.retirement_ready());
    assert_eq!(observer.retirements.len(), 6);
    assert!(observer.retirement_ready());
    assert_eq!(observer.retirements.front().unwrap().entity, victim);
    service.publish_retirement(peer).unwrap();
    let observer = service.observers.get_mut(&peer).unwrap();
    assert!(!observer.retirement_ready());
    assert_eq!(observer.retirements.len(), 1);
    assert!(service.knows(peer, victim));
    assert_eq!(
        acknowledge(&mut service, peer),
        vec![
            ObjectControl::Delete {
                object_id: victim.0,
                instance_sequence: 0
            }
            .encode()
        ]
    );
    assert!(!service.knows(peer, victim));
    let observer = service.observers.get_mut(&peer).unwrap();
    assert!(!observer.retirement_ready());
    assert!(observer.retirements.is_empty());
    service
        .register_object(1, 1, 20, description(corpse.0), vec![])
        .unwrap();
    stage(&mut service, peer, 20, &[corpse.0], 1.);
    assert!(!acknowledge(&mut service, peer).is_empty());
    assert!(service.knows(peer, corpse));
}

#[test]
fn unseen_retirement_remains_a_barrier_until_older_reads_finish() {
    let mut service = VisibilityService::new(limits()).unwrap();
    let peer = key(1);
    service.bind(peer, binding(1)).unwrap();
    service
        .register_object(1, 1, 0, description(2), vec![])
        .unwrap();
    let read = visibility_read(&mut service, peer, 1, &[2]);
    service.retire_object(EntityId(3), 2).unwrap();
    let held = |service: &mut VisibilityService| {
        let observer = service.observers.get_mut(&peer).unwrap();
        assert!(!observer.retirement_ready());
        assert_eq!(observer.retirements.len(), 1);
    };
    held(&mut service);
    service.accept_visibility(read).unwrap();
    held(&mut service);
    let view = object_view_read(&mut service, peer, 1, 1.);
    held(&mut service);
    service.accept_views_inner(&view, None).unwrap();
    held(&mut service);
    acknowledge(&mut service, peer);
    let observer = service.observers.get_mut(&peer).unwrap();
    assert!(!observer.retirement_ready());
    assert!(observer.retirements.is_empty());
}

use super::*;

#[test]
fn trade_requires_a_visible_current_incarnation_even_during_reliable_backpressure() {
    let mut service = VisibilityService::new(limits()).unwrap();
    let observer = key(1);
    let peer = EntityId(2);
    service.bind(observer, binding(1)).unwrap();
    service
        .register_object(1, 1, 0, description(2), vec![])
        .unwrap();
    let allowed = |s: &VisibilityService| s.trade_target_visible(observer, binding(1), peer);
    assert!(!allowed(&service));
    stage(&mut service, observer, 1, &[2], 1.);
    assert!(!allowed(&service));
    acknowledge(&mut service, observer);
    assert!(allowed(&service));
    assert!(!service.trade_target_visible(observer, binding(3), peer));
    let hidden = visibility_read(&mut service, observer, 2, &[]);
    service.accept_visibility(hidden).unwrap();
    assert!(!allowed(&service));
    let views = object_view_read(&mut service, observer, 2, 1.);
    service.accept_views_inner(&views, None).unwrap();
    acknowledge(&mut service, observer);
    assert!(service.knows(observer, peer));
    assert!(!allowed(&service));
    stage(&mut service, observer, 3, &[2], 2.);
    acknowledge(&mut service, observer);
    assert!(allowed(&service));
}

use super::*;

#[test]
fn projectile_audience_pressure_cannot_erase_the_oldest_or_latest_observer() {
    let mut audience = Audience::default();
    let mut links = MAX_EXPOSURES - 2;
    for g in [90, 12, 12, 40, 100] {
        audience.exposed(g, &mut links);
    }
    assert_eq!(links, MAX_EXPOSURES - 2);
    for g in [12, 40, 90, 100] {
        assert!(audience.held(&BTreeSet::from([g])));
    }
    assert!(!audience.held(&BTreeSet::from([101])));
}

use super::*;

#[test]
fn exhausted_projectile_instance_cannot_return_to_the_pool() {
    let lease = ProjectileLease {
        alias: EntityId(0xffff_fffe),
        epoch: 1,
        instance: u16::MAX,
        previous: None,
    };
    let guid = ObjectGuid(0x8000_0001_0000_0042);
    assert!(lease.accepts(guid));
    assert!(lease.retire(guid, Duration::ZERO).is_none());
}

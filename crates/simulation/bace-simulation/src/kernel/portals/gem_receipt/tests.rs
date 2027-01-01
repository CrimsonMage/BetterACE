//! Exercise the kernel handoff after item, motion and portal checks. The DB
//! adapter separately tests the same receipt against frozen player rows.
use super::*;
use crate::kernel::magic_components_fixture::{component_kernel, register_component_caster};

const ACTOR: EntityId = EntityId(1);
const ITEM: EntityId = EntityId(0x8000_000a);
fn fixture() -> Kernel {
    let mut k = component_kernel(16);
    register_component_caster(&mut k);
    k.configure_npc_services_with_quests(
        Arc::new(bace_random::RandomRoot::new([4; 32], 1).unwrap()),
        5000,
        vec![(QUEST.into(), QuestDefinition::new(QUEST, 0, 1))],
    )
    .unwrap();
    k.register_quest_registry(ACTOR, QuestRegistry::new(8).unwrap())
        .unwrap();
    k
}
fn stage(k: &mut Kernel) -> PortalServiceReceipt {
    let m = k
        .portal_teleport(
            ACTOR,
            PortalPosition {
                cell: 1,
                origin: [9., 0., 0.5],
                rotation: [1., 0., 0., 0.],
            },
        )
        .unwrap();
    k.stage_owned_portal_request(
        ACTOR,
        m.expected_epoch,
        0,
        PortalServiceOrigin::FacilityHub {
            item: ITEM,
            revision: 1,
        },
        0,
        PortalServiceEffect::Teleport(vec![m]),
        None,
    )
    .unwrap();
    let held = k.take_portal_proposal().unwrap();
    assert!(held.gem.is_some());
    PortalServiceReceipt {
        operation: held.operation,
        actor: ACTOR,
        after_revision: held.after_revision,
        revisions: vec![(ACTOR, held.after_revision)],
    }
}
fn unspent(k: &Kernel) {
    assert!(k.npc_quest(ACTOR, QUEST).is_none());
    assert_eq!(k.check_portal_gem_cooldown(ACTOR), Ok(()));
}
fn spent_once(k: &mut Kernel) {
    assert_eq!(k.npc_quest(ACTOR, QUEST).unwrap().completions, 1);
    assert_eq!(
        k.check_portal_gem_cooldown(ACTOR),
        Err(PortalError::RecentTeleport)
    );
    let mut count = 0;
    while let Some(event) = k.take_magic_event() {
        if let crate::MagicEvent::Enchantment { actor, entry } = event {
            assert_eq!(
                (actor, entry.spell, entry.caster, entry.spec.duration),
                (ACTOR, 0x80dd, ITEM.0, 30.)
            );
            count += 1;
        }
    }
    assert_eq!(count, 1);
}
#[test]
fn facility_gem_portal_rollback_retry_and_replay() {
    let mut k = fixture();
    let mut bad = stage(&mut k);
    unspent(&k);
    bad.revisions.clear();
    assert_eq!(k.confirm_portal_committed(&bad), Err(PortalError::Conflict));
    k.reject_portal_proposal(bad.operation).unwrap();
    assert!(!k.magic.registry_reserved(ACTOR));
    unspent(&k);
    let receipt = stage(&mut k);
    k.confirm_portal_committed(&receipt).unwrap();
    k.service_portals();
    unspent(&k);
    k.service_portals();
    assert!(k.confirm_portal_committed(&receipt).is_err());
    k.service_portals();
    spent_once(&mut k);
    assert_eq!(
        k.characters.get(ACTOR).unwrap().revision(),
        receipt.after_revision
    );
    assert!(!k.magic.registry_reserved(ACTOR));
    assert!(matches!(
        k.take_portal_event(),
        Some(PortalServiceEvent::Hidden { .. })
    ));
    assert!(matches!(
        k.take_portal_event(),
        Some(PortalServiceEvent::Teleported { .. })
    ));
}
#[test]
fn facility_gem_death_after_commit_preserves_paid_effects_and_redirties_pose() {
    let mut k = fixture();
    let receipt = stage(&mut k);
    k.confirm_portal_committed(&receipt).unwrap();
    k.service_portals();
    k.world
        .apply_vital_batch(
            &[VitalMutation {
                actor: ACTOR,
                vital: EntityVital::Health,
                before: 50,
                after: 0,
            }],
            None,
        )
        .unwrap();
    k.service_portals();
    spent_once(&mut k);
    assert_eq!(
        k.characters.get(ACTOR).unwrap().revision(),
        receipt.after_revision + 1
    );
    assert!(!k.world.is_in_portal_transit(ACTOR));
    assert!(matches!(
        k.take_portal_event(),
        Some(PortalServiceEvent::Hidden { .. })
    ));
    assert!(matches!(
        k.take_portal_event(),
        Some(PortalServiceEvent::AbortedAfterCommit { .. })
    ));
}

//! Timings/text from ACE 47edade3 Player_Death.HandleSuicide and SuicideMessages.
use super::{tests::fixture, *};
use crate::{PlayerDeathEvent, RecallCommand, RecallEvent};
use bace_interactions::{PortalAccess, PortalLinks, RecallError, RecallKind};
const ACTOR: EntityId = EntityId(0x50000001);

fn context(sequence: u32) -> ActionContext {
    ActionContext {
        actor: ACTOR,
        session: bace_gameplay_api::SessionId(1),
        account: bace_types::AccountId(1),
        sequence,
    }
}
fn speech(k: &mut Kernel, expected: Option<&'static str>) {
    assert_eq!(
        k.take_recall_event(),
        Some(RecallEvent::DeathCountdown {
            context: context(1),
            speech: expected
        })
    );
    assert!(k.take_recall_event().is_none());
}
fn countdown() -> Kernel {
    let mut k = fixture();
    k.apply_recall_command(RecallCommand::Die {
        context: context(1),
    })
    .unwrap();
    speech(&mut k, Some("I feel faint..."));
    k
}
fn finish_speech(k: &mut Kernel) {
    for line in [
        "My sight is growing dim...",
        "My life is flashing before my eyes...",
        "I see a light...",
        "Oh cruel, cruel world!",
    ] {
        k.tick += 89;
        k.step_recalls();
        assert!(k.take_recall_event().is_none());
        k.tick += 1;
        k.step_recalls();
        speech(k, Some(line));
    }
}

#[test]
fn die_uses_five_three_second_intervals_and_one_normal_death() {
    let mut k = countdown();
    k.apply_recall_command(RecallCommand::Die {
        context: context(2),
    })
    .unwrap();
    // An unrelated action interrupt cannot reset or cancel a death deadline.
    k.apply_recall_command(RecallCommand::Cancel { actor: ACTOR })
        .unwrap();
    finish_speech(&mut k);
    k.tick += 89;
    k.step_recalls();
    assert_eq!(k.world.combatant(ACTOR).unwrap().health(), 100);
    k.tick += 1;
    k.step_recalls();
    assert_eq!(k.world.combatant(ACTOR).unwrap().health(), 0);
    assert!(matches!(
        k.take_player_death_event(),
        Some(PlayerDeathEvent::Prepare { actor: ACTOR, .. })
    ));
    k.tick += 1;
    k.step_recalls();
    assert!(k.take_player_death_event().is_none());
    assert!(!k.recalls.dying.contains_key(&ACTOR));
}
#[test]
fn countdown_respects_health_reservations() {
    let mut k = countdown();
    finish_speech(&mut k);
    let token = bace_world::VitalReservationToken {
        domain: bace_world::VitalReservationDomain::Equipment,
        operation: 7,
    };
    k.world
        .reserve_vitals(&[(ACTOR, bace_entity::EntityVital::Health)], token)
        .unwrap();
    k.tick += 90;
    k.step_recalls();
    assert_eq!(k.world.combatant(ACTOR).unwrap().health(), 100);
    k.world.release_vitals(token);
    k.tick += 1;
    k.step_recalls();
    assert!(matches!(
        k.take_player_death_event(),
        Some(PlayerDeathEvent::Prepare { actor: ACTOR, .. })
    ));
}
#[test]
fn dead_or_in_transit_receives_only_a_busy_error() {
    for transit in [true, false] {
        let mut k = fixture();
        if transit {
            let epoch = k.world.actor_state(ACTOR).unwrap().1.epoch();
            k.world.begin_portal_transit(&[(ACTOR, epoch)], 1).unwrap();
        } else {
            k.world.damage_unattributed(ACTOR, 100).unwrap();
        }
        k.apply_recall_command(RecallCommand::Die {
            context: context(1),
        })
        .unwrap();
        speech(&mut k, None);
        assert!(!k.recalls.dying.contains_key(&ACTOR));
    }
}

#[test]
fn detach_fatal_damage_or_portal_invalidates_queued_die() {
    for cause in 0..4 {
        let mut k = countdown();
        finish_speech(&mut k);
        match cause {
            0 => {
                k.characters
                    .take_complete(CharacterBinding {
                        actor: ACTOR,
                        session: context(1).session,
                        account: context(1).account,
                    })
                    .unwrap();
            }
            1 => {
                k.world.damage_unattributed(ACTOR, 100).unwrap();
                k.begin_player_death(ACTOR, None).unwrap();
                k.take_player_death_event().unwrap();
            }
            2 => {
                let epoch = k.world.actor_state(ACTOR).unwrap().1.epoch();
                k.world.begin_portal_transit(&[(ACTOR, epoch)], 1).unwrap();
            }
            _ => k
                .world
                .teleport(ACTOR, CellId(1), Vec3::new(2., 0., 0.5))
                .unwrap(),
        }
        k.tick += 90;
        k.step_recalls();
        assert!(!k.recalls.dying.contains_key(&ACTOR));
        assert!(k.take_player_death_event().is_none());
        if cause != 1 {
            assert_eq!(k.world.combatant(ACTOR).unwrap().health(), 100);
        }
    }
}
#[test]
fn countdown_denies_recall_and_foreign_session_cannot_start_it() {
    let mut k = fixture();
    let mut stale = context(100);
    stale.session = bace_gameplay_api::SessionId(2);
    k.apply_recall_command(RecallCommand::Die { context: stale })
        .unwrap();
    assert!(k.take_recall_event().is_none());
    k.register_portal_links(
        ACTOR,
        PortalLinks::new(0, &[], &[]).unwrap(),
        PortalAccess {
            level: 200,
            pk_status: 2,
            pk_recent: false,
            olthoi: false,
            vitae: false,
            account_15_days: true,
            entitlement: u32::MAX,
            advocate: false,
            quest_allowed: true,
            teleporting: false,
            recently_teleported: false,
            ignore_restrictions: false,
            enforce_maximum_level: true,
        },
    )
    .unwrap();
    k.apply_recall_command(RecallCommand::Die {
        context: context(1),
    })
    .unwrap();
    speech(&mut k, Some("I feel faint..."));
    k.apply_recall_command(RecallCommand::Start {
        context: context(2),
        kind: RecallKind::Lifestone,
        animation_seconds: 1.,
    })
    .unwrap();
    assert_eq!(
        k.take_recall_event(),
        Some(RecallEvent::Rejected {
            context: context(2),
            error: RecallError::Busy
        })
    );
}

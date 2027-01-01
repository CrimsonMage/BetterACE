//! Pinned ACE Player.HandleActionEnterPkLite and PKModifier.ActOnUse.
//! Synthetic motion tests distinguish the object animation from avatar motion.
use super::*;
use bace_interactions::bindings::{AltarAnimation, BindingKind, PkAltar, PkResponse as R};
use bace_simulation::{PlayerDeathState, PreparedBindingObject};

fn pk(status: u32, level: u8, last_pk_kill: Option<f64>) -> Kernel {
    let mut k = prepared();
    k.set_social_epoch(2000).unwrap();
    k.register_player_death_state(
        EntityId(1),
        PlayerDeathState {
            pk_status: status,
            pk_level: level,
            last_pk_kill,
            ..Default::default()
        },
    )
    .unwrap();
    k
}
fn lite(k: &mut Kernel, sequence: u32) {
    let before_revision = k.character(EntityId(1)).unwrap().revision();
    let motion = recall_motion::motion_command(0x1000_0167, 4);
    k.apply_recall_command(RecallCommand::UseBinding {
        context: context(sequence),
        object: EntityId(1),
        before_revision,
        animation_seconds: motion.nominal_duration_seconds(),
        style: None,
        motion,
    })
    .unwrap();
}
fn source(modifier: i8) -> PkAltar {
    PkAltar {
        modifier,
        minimum_seconds: 900.,
        success: AltarAnimation {
            motion: 0x1000_0051,
            ticks: 5,
        },
        failure: Some(AltarAnimation {
            motion: 0x1000_0052,
            ticks: 3,
        }),
        name: "Altar".into(),
        already: "Already.".into(),
        unavailable: "Disabled.".into(),
    }
}
fn altar(k: &mut Kernel, modifier: i8) {
    k.register_binding_object(PreparedBindingObject {
        kind: BindingKind::PkAltar,
        entity: EntityId(2),
        use_radius: 5.,
        use_message: "Changed.".into(),
        altar: Some(Arc::new(source(modifier))),
    })
    .unwrap();
    k.apply_recall_command(RecallCommand::UseAltar {
        context: context(1),
        object: EntityId(2),
    })
    .unwrap();
}
#[test]
fn lite_entry_requires_completed_avatar_motion_and_permanent_npk() {
    let mut k = pk(2, 0, None);
    let before = k.character(EntityId(1)).unwrap().revision();
    lite(&mut k, 1);
    assert!(matches!(
        k.take_recall_event(),
        Some(RecallEvent::BindingStarted {
            object: EntityId(1),
            ..
        })
    ));
    assert_eq!(k.player_death_state(EntityId(1)).unwrap().pk_status, 2);
    for _ in 0..24 {
        step(&mut k);
    }
    assert!(matches!(
        k.take_recall_event(),
        Some(RecallEvent::PkFinished {
            response: R::EnteredLite,
            ..
        })
    ));
    let state = k.player_death_state(EntityId(1)).unwrap();
    assert_eq!((state.pk_status, state.pk_level), (64, 0));
    assert_eq!(
        k.world().combatant(EntityId(1)).unwrap().death_pk_status(),
        Some(64)
    );
    assert_eq!(k.character(EntityId(1)).unwrap().revision(), before + 1);
    lite(&mut k, 2);
    assert!(matches!(
        k.take_recall_event(),
        Some(RecallEvent::PkFinished {
            response: R::NotPermanentNpk,
            ..
        })
    ));
}
#[test]
fn altar_uses_target_animation_and_enforces_kill_specific_900_second_cutoff() {
    for (status, level, modifier, last, expected, reply, motion) in [
        (2, 0, 1, None, 4, R::Changed(4), 0x1000_0051),
        (4, 1, -1, Some(1100.), 2, R::Changed(2), 0x1000_0051),
        (4, 1, -1, Some(1101.), 4, R::Dissonance, 0x1000_0052),
    ] {
        let mut k = pk(status, level, last);
        altar(&mut k, modifier);
        let start = k.take_recall_event();
        assert!(
            matches!(start,Some(RecallEvent::AltarMotion{object:EntityId(2),motion:m,..}) if m==motion),
            "{start:?}"
        );
        assert!(k.world().source_motion_token(EntityId(1)).is_none());
        assert_eq!(k.player_death_state(EntityId(1)).unwrap().pk_status, status);
        for _ in 0..8 {
            step(&mut k);
        }
        let event = k.take_recall_event();
        assert!(
            matches!(event,Some(RecallEvent::PkFinished{response,..}) if response==reply),
            "{event:?}"
        );
        let state = k.player_death_state(EntityId(1)).unwrap();
        assert_eq!(
            (state.pk_status, state.pk_level),
            (expected, u8::from(expected == 4))
        );
        assert!(k.take_portal_proposal().is_none());
    }
}
#[test]
fn same_status_and_pklite_reject_altar_and_retirement_cancels_timer() {
    for (status, level, reply) in [(4, 1, R::Already), (64, 0, R::LiteRestricted)] {
        let mut k = pk(status, level, None);
        altar(&mut k, 1);
        assert!(
            matches!(k.take_recall_event(),Some(RecallEvent::PkFinished{response,..}) if response==reply)
        );
    }
    let mut k = pk(2, 0, None);
    altar(&mut k, 1);
    k.take_recall_event();
    k.unregister_binding_objects(&[EntityId(2)]).unwrap();
    assert!(matches!(
        k.take_recall_event(),
        Some(RecallEvent::Cancelled { .. })
    ));
    for _ in 0..8 {
        step(&mut k);
    }
    assert_eq!(k.player_death_state(EntityId(1)).unwrap().pk_status, 2);
}

#[test]
fn altar_and_lite_refuse_respite_before_animation() {
    let mut k = prepared();
    let state = PlayerDeathState {
        pk_respite_elapsed: Some(1.),
        pk_level: 1,
        pk_status: 2,
        ..Default::default()
    };
    k.register_player_death_state(EntityId(1), state).unwrap();
    let revision = k.character(EntityId(1)).unwrap().revision();
    altar(&mut k, 1);
    assert!(matches!(
        k.take_recall_event(),
        Some(RecallEvent::PkFinished {
            response: R::Recovery,
            ..
        })
    ));
    assert_eq!(k.character(EntityId(1)).unwrap().revision(), revision);
    lite(&mut k, 2);
    assert!(matches!(
        k.take_recall_event(),
        Some(RecallEvent::PkFinished {
            response: R::NotPermanentNpk,
            ..
        })
    ));
}

#[test]
fn altar_respects_forced_servers_advocates_and_exclusive_use() {
    use bace_interactions::bindings::PkAccess;
    let player = PkAccess {
        status: 2,
        ..Default::default()
    };
    for (access, expected) in [
        (
            PkAccess {
                forced_server: true,
                ..player
            },
            R::Disabled,
        ),
        (
            PkAccess {
                olthoi: true,
                ..player
            },
            R::Olthoi,
        ),
        (PkAccess { level: 3, ..player }, R::Disabled),
        (
            PkAccess {
                advocate: true,
                ..player
            },
            R::Advocate,
        ),
        (
            PkAccess {
                busy: true,
                ..player
            },
            R::Busy,
        ),
        (
            PkAccess {
                altar_busy: true,
                ..player
            },
            R::InUse,
        ),
    ] {
        assert_eq!(source(1).activate(access), Err(expected));
    }
}

#[test]
fn arena_commands_use_live_pk_status_and_the_matching_destination_pool() {
    for (status, level, denied_kind, denied_error, allowed_kind, range) in [
        (
            4,
            1,
            RecallKind::PklArena,
            RecallError::PklOnly,
            RecallKind::PkArena,
            1.0..=5.0,
        ),
        (
            64,
            0,
            RecallKind::PkArena,
            RecallError::PkOnly,
            RecallKind::PklArena,
            6.0..=10.0,
        ),
    ] {
        let mut k = pk(status, level, None);
        let request = |kind, sequence| RecallCommand::Start {
            context: context(sequence),
            kind,
            animation_seconds: 0.1,
        };
        k.apply_recall_command(request(denied_kind, 1)).unwrap();
        assert!(
            matches!(k.take_recall_event(), Some(RecallEvent::Rejected { error, .. }) if error == denied_error)
        );
        assert!(k.take_portal_proposal().is_none());
        k.apply_recall_command(request(allowed_kind, 2)).unwrap();
        assert!(matches!(
            k.take_recall_event(),
            Some(RecallEvent::Started { .. })
        ));
        for _ in 0..6 {
            step(&mut k);
        }
        let ticket = k.take_portal_proposal().unwrap();
        let bace_simulation::PortalServiceEffect::Teleport(moves) = ticket.effect else {
            panic!("expected an arena teleport")
        };
        assert!(range.contains(&moves[0].position.x));
    }
}

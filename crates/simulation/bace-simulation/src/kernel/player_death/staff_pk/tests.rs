use super::super::tests::{fixture, prepare_with_killer};
use super::*;
use crate::{PkStatusOrigin as Origin, PlayerDeathEvent};
use bace_gameplay_api::{
    SessionId,
    social::{SocialEvent, SocialIdentity},
    staff::{StaffAction, StaffCommand, StaffPrivileges, StaffRegistration},
};
use bace_social::{SocialPreferences, SocialPresence};

const ACTOR: EntityId = EntityId(0x5000_0001);
const BINDING: CharacterBinding = CharacterBinding {
    actor: ACTOR,
    session: SessionId(1),
    account: bace_types::AccountId(1),
};

fn entered() -> Kernel {
    let mut kernel = fixture();
    kernel
        .register_character_ui(
            BINDING,
            crate::OwnedUiState {
                state: Default::default(),
                known_spells: vec![],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
    kernel
        .register_staff(StaffRegistration {
            binding: BINDING,
            privileges: StaffPrivileges {
                account_access: 4,
                developer: true,
                ..Default::default()
            },
        })
        .unwrap();
    kernel
        .register_social_presence(
            SocialPresence {
                identity: SocialIdentity {
                    character: ACTOR,
                    account: BINDING.account,
                    name: "Dev".into(),
                },
                access: 4,
                online: true,
                appear_offline: false,
                afk: false,
                gagged: false,
                olthoi: false,
                no_olthoi_talk: false,
                ignore_fellowship_requests: false,
                auto_accept_fellowship: false,
                share_fellowship_loot: false,
                society: 0,
                listen_allegiance: false,
                listen_general: false,
                listen_trade: false,
                listen_lfg: false,
                listen_roleplay: false,
                listen_society: false,
            },
            SocialPreferences::default(),
        )
        .unwrap();
    kernel.social.events.clear();
    kernel
}

fn command(mode: Mode, sequence: u32, sudo: bool) -> StaffCommand {
    StaffCommand {
        token: u64::from(sequence),
        action: StaffAction::PlayerKiller {
            context: ActionContext {
                actor: ACTOR,
                session: BINDING.session,
                account: BINDING.account,
                sequence,
            },
            mode,
            sudo,
        },
    }
}

fn outcome(k: &mut Kernel, expected: Result<(), StaffError>) {
    assert!(
        matches!(k.take_staff_event(), Some(StaffEvent::Outcome{result,actor:Some(ACTOR),..}) if result == expected)
    );
}

#[test]
fn staff_pk_matches_handle_pk_status_level_and_audit_vectors() {
    let mut k = entered();
    k.apply_staff_command(command(Mode::Inspect, 1, false))
        .unwrap();
    assert!(
        matches!(k.take_staff_event(),Some(StaffEvent::Inspection{lines,..}) if lines == ["Your current PK state is: NPK\nYou can change it to the following:\nNPK      = Non-Player Killer\nPK       = Player Killer\nPKL      = Player Killer Lite\nFree     = Can kill anything\n"])
    );
    outcome(&mut k, Ok(()));
    assert!(k.take_player_death_event().is_none());
    assert!(k.take_social_event().is_none());
    assert_eq!(k.character(ACTOR).unwrap().revision(), 0);
    for (seq, mode, status, level, name) in [
        (2, Mode::Pk, 4, 1, "PK"),
        (3, Mode::PkLite, 64, 0, "PKLite"),
        (4, Mode::Free, 32, 3, "Free"),
        (5, Mode::Npk, 2, 0, "NPK"),
    ] {
        k.apply_staff_command(command(mode, seq, false)).unwrap();
        outcome(&mut k, Ok(()));
        let state = k.player_death_state(ACTOR).unwrap();
        assert_eq!((state.pk_status, state.pk_level), (status, level));
        assert_eq!(k.character(ACTOR).unwrap().revision(), u64::from(seq - 1));
        assert_eq!(
            k.world.combatant(ACTOR).unwrap().death_pk_status(),
            Some(status)
        );
        assert_eq!(
            k.take_player_death_event(),
            Some(PlayerDeathEvent::PkStatus {
                actor: ACTOR,
                status,
                origin: Origin::Staff(name),
                recipient: Some(BINDING)
            })
        );
        assert!(
            matches!(k.take_social_event(),Some(SocialEvent::Chat{accepted,..})
            if accepted.text == format!("Dev changed their PK state to {name}.") && accepted.channel == bace_gameplay_api::social::ChatChannel::Audit)
        );
    }
}

#[test]
fn staff_pk_authority_replay_and_pressure_fail_without_partial_change() {
    let mut k = entered();
    k.refresh_staff(StaffRegistration {
        binding: BINDING,
        privileges: StaffPrivileges {
            account_access: 4,
            ..Default::default()
        },
    })
    .unwrap();
    k.apply_staff_command(command(Mode::Free, 1, false))
        .unwrap();
    outcome(&mut k, Err(StaffError::NotAuthorized));
    assert!(k.take_social_event().is_none());
    let old = k.social.capacity;
    k.social.capacity = 0;
    let retained = k
        .apply_staff_command(command(Mode::Pk, 2, true))
        .unwrap_err();
    assert_eq!(k.character(ACTOR).unwrap().revision(), 0);
    assert!(k.take_player_death_event().is_none());
    k.social.capacity = old;
    k.apply_staff_command(*retained).unwrap();
    outcome(&mut k, Ok(()));
    k.apply_staff_command(command(Mode::Free, 2, true)).unwrap();
    outcome(&mut k, Err(StaffError::Stale));
    assert_eq!(k.player_death_state(ACTOR).unwrap().pk_status, 4);
    assert_eq!(k.character(ACTOR).unwrap().revision(), 1);
    assert_eq!(k.social.events.len(), 1);
    assert_eq!(k.player_deaths.events.len(), 1);
}

#[test]
fn staff_pktimer_only_updates_the_issuers_live_pk_activity() {
    let mut k = entered();
    k.tick = 49;
    k.apply_staff_command(command(Mode::UpdateTimer, 1, false))
        .unwrap();
    assert!(
        matches!(k.take_staff_event(),Some(StaffEvent::Inspection{lines,..}) if lines == ["Updated PK timer"])
    );
    outcome(&mut k, Ok(()));
    k.tick = 629;
    assert!(k.pk_timer_active(ACTOR));
    k.tick = 630;
    assert!(!k.pk_timer_active(ACTOR));
    assert_eq!(k.character(ACTOR).unwrap().revision(), 0);
    assert!(k.take_social_event().is_none());
    assert!(k.take_player_death_event().is_none());
}

#[test]
fn pk_death_waits_for_commit_then_publishes_the_correct_respite_transition() {
    for (mode, origin, restored) in [
        (Mode::Pk, Origin::Death, 4),
        (Mode::PkLite, Origin::LiteDeath, 2),
    ] {
        let mut k = entered();
        k.death_policy.pk_respite_seconds = 5;
        k.apply_staff_command(command(mode, 1, false)).unwrap();
        outcome(&mut k, Ok(()));
        k.take_player_death_event().unwrap();
        let before = k.player_death_state(ACTOR).unwrap().clone();
        let prepared = prepare_with_killer(&mut k, Some(EntityId(0x5000_0002)));
        k.prepare_player_death(prepared).map_err(|e| e.0).unwrap();
        let t = k.take_player_death_proposal().unwrap();
        assert_eq!(t.after.pk_status, 2);
        assert_eq!(t.after.pk_respite_elapsed, Some(0.));
        assert_eq!(k.player_death_state(ACTOR), Some(&before));
        assert!(k.take_player_death_event().is_none());
        if mode == Mode::PkLite {
            assert!(t.corpse_items.is_empty());
            assert_eq!(t.after.vitae_pool, before.vitae_pool);
        }
        let receipt = crate::PlayerDeathReceipt {
            operation: t.operation,
            actor: ACTOR,
            after_revision: t.after_revision,
            inventory: crate::InventoryReceipt {
                operation: t.inventory.operation,
                revisions: t
                    .inventory
                    .proposal
                    .changes
                    .iter()
                    .map(|c| (c.after.id, c.after.revision))
                    .collect(),
            },
        };
        k.confirm_player_death_committed_at(&receipt, 100_000)
            .unwrap();
        let mut transitions = Vec::new();
        for _ in 0..330 {
            k.step().unwrap();
            while k.take_magic_event().is_some() {}
            while k.take_portal_event().is_some() {}
            while let Some(event) = k.take_player_death_event() {
                if let PlayerDeathEvent::PkStatus {
                    actor: ACTOR,
                    status,
                    origin,
                    recipient: Some(BINDING),
                } = event
                {
                    transitions.push((origin, status));
                }
            }
        }
        let mut expected = vec![(origin, 2)];
        if mode == Mode::Pk {
            expected.push((Origin::Restored, 4));
        }
        assert_eq!(transitions, expected);
        assert_eq!(k.player_death_state(ACTOR).unwrap().pk_status, restored);
        assert_eq!(
            k.player_death_state(ACTOR).unwrap().pk_respite_elapsed,
            None
        );
    }
}

#[test]
fn pk_altar_cooldown_stamps_only_the_pk_killer_once() {
    use bace_character::{CharacterProgression, ProgressionTables, RankTable};
    use std::sync::Arc;
    let killer = EntityId(0x5000_0002);
    for (mode, expected) in [
        (Mode::Pk, Some(1000.5)),
        (Mode::PkLite, None),
        (Mode::Npk, None),
    ] {
        let mut k = entered();
        if mode != Mode::Npk {
            k.apply_staff_command(command(mode, 1, false)).unwrap();
            outcome(&mut k, Ok(()));
            k.take_player_death_event().unwrap();
        }
        let table = RankTable::new(&[0, 10]).unwrap();
        let tables = Arc::new(ProgressionTables {
            attributes: table.clone(),
            vitals: table.clone(),
            trained_skills: table.clone(),
            specialized_skills: table,
        });
        k.characters
            .register(
                CharacterBinding {
                    actor: killer,
                    account: bace_types::AccountId(2),
                    session: SessionId(2),
                },
                CharacterProgression::new(&[], tables, 0, 0).unwrap(),
            )
            .unwrap();
        k.register_player_death_state(killer, k.player_death_state(ACTOR).unwrap().clone())
            .unwrap();
        k.social.epoch = 1000;
        k.tick = 15;
        prepare_with_killer(&mut k, Some(killer));
        k.tick = 45;
        k.begin_player_death(ACTOR, Some(killer)).unwrap();
        assert_eq!(k.player_death_state(killer).unwrap().last_pk_kill, expected);
        assert_eq!(
            k.character(killer).unwrap().revision(),
            u64::from(expected.is_some())
        );
        assert_eq!(k.player_death_state(ACTOR).unwrap().last_pk_kill, None);
    }
}

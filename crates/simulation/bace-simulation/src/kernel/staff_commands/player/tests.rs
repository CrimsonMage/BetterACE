use super::*;
use bace_character::{CharacterProgression, ProgressionTables, RankTable};
use bace_gameplay_api::{
    CharacterBinding, SessionId,
    staff::{StaffPrivileges, StaffRegistration},
};
use bace_types::{AccountId, EntityId};
use std::sync::Arc;

fn setup() -> (crate::Kernel, ActionContext) {
    let mut kernel = crate::synthetic_scenario(1, 0).unwrap();
    let rank = RankTable::new(&[0, 10]).unwrap();
    let context = ActionContext {
        actor: EntityId(1),
        account: AccountId(7),
        session: SessionId(9),
        sequence: 1,
    };
    let binding = CharacterBinding {
        actor: context.actor,
        account: context.account,
        session: context.session,
    };
    kernel
        .register_character(
            binding,
            CharacterProgression::new(
                &[],
                Arc::new(ProgressionTables {
                    attributes: rank.clone(),
                    vitals: rank.clone(),
                    trained_skills: rank.clone(),
                    specialized_skills: rank,
                }),
                0,
                0,
            )
            .unwrap(),
        )
        .unwrap();
    kernel
        .register_staff(StaffRegistration {
            binding,
            privileges: StaffPrivileges::default(),
        })
        .unwrap();
    kernel
        .register_character_ui(
            binding,
            crate::OwnedUiState {
                state: Default::default(),
                known_spells: vec![1, 2],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
    (kernel, context)
}

#[test]
fn player_config_rechecks_identity_updates_the_ui_owner_and_preserves_no_op_revision() {
    let (mut kernel, mut context) = setup();
    let request = |enabled| PlayerCommand::Configure {
        name: "AllowGive".into(),
        group: 1,
        mask: 0x40,
        enabled,
    };
    let revision = kernel.character(context.actor).unwrap().revision();
    assert_eq!(
        kernel.player_command(
            ActionContext {
                session: SessionId(10),
                ..context
            },
            request(None)
        ),
        Err(StaffError::NotBound)
    );
    assert_eq!(kernel.character_ui(context.actor).unwrap().options1, 0);
    kernel.player_command(context, request(None)).unwrap();
    assert_eq!(kernel.character_ui(context.actor).unwrap().options1, 0x40);
    assert_eq!(
        kernel.character(context.actor).unwrap().revision(),
        revision + 1
    );
    assert_eq!(
        kernel.take_staff_event(),
        Some(StaffEvent::PlayerOption {
            context,
            text: "Character option AllowGive is now on.".into(),
            changed: true,
        })
    );
    context.sequence += 1;
    kernel.player_command(context, request(Some(true))).unwrap();
    assert_eq!(
        kernel.character(context.actor).unwrap().revision(),
        revision + 1
    );
    assert!(matches!(
        kernel.take_staff_event(),
        Some(StaffEvent::PlayerOption { changed: false, .. })
    ));
    assert!(
        kernel
            .player_command(context, request(Some(false)))
            .is_err()
    );
    assert_eq!(kernel.character_ui(context.actor).unwrap().options1, 0x40);
    assert!(kernel.take_staff_event().is_none());
}

#[test]
fn player_commands_read_live_quest_progress_and_toggle_only_the_authenticated_caster() {
    let (mut kernel, mut context) = setup();
    let mut quests = bace_quests::QuestRegistry::new(10).unwrap();
    let change = quests
        .propose(
            "TimedQuest@note",
            bace_quests::QuestMutation::Stamp,
            None,
            122,
        )
        .unwrap();
    quests.adopt(change).unwrap();
    kernel
        .register_quest_registry(context.actor, quests)
        .unwrap();
    kernel
        .player_command(context, PlayerCommand::Quests)
        .unwrap();
    assert_eq!(
        kernel.take_staff_event(),
        Some(StaffEvent::QuestLog {
            context,
            rows: vec![("TIMEDQUEST".to_owned(), 1, 122)],
        })
    );
    for expected in ["enabled", "disabled"] {
        context.sequence += 1;
        kernel
            .player_command(context, PlayerCommand::CastMeter(None))
            .unwrap();
        assert_eq!(
            kernel.take_staff_event(),
            Some(StaffEvent::Inspection {
                context,
                target: context.actor,
                lines: vec![format!("Cast efficiency meter {expected}")],
            })
        );
    }
    context.sequence += 1;
    kernel
        .player_command(context, PlayerCommand::FixCast)
        .unwrap();
    assert!(kernel.take_staff_event().is_none());
    assert!(kernel.social.events.is_empty());
}

#[test]
fn remove_spell_c2s_cannot_learn_or_publish_changes_before_a_matching_commit() {
    let (mut kernel, mut context) = setup();
    let actor = context.actor;
    let old_revision = kernel.character(actor).unwrap().revision();
    assert_eq!(
        kernel.prepare_player_forget_spell(
            ActionContext {
                session: SessionId(10),
                ..context
            },
            1,
            1
        ),
        Err(StaffError::NotBound)
    );
    assert_eq!(kernel.prepare_player_forget_spell(context, 1, 3), Ok(false));
    assert!(kernel.take_staff_event().is_none());
    context.sequence += 1;
    kernel
        .apply_staff_command(StaffCommand {
            token: 2,
            action: A::ForgetSpell { context, spell: 1 },
        })
        .unwrap();
    let Some(StaffEvent::SpellProposal(ticket)) = kernel.take_staff_event() else {
        panic!("expected durable proposal")
    };
    assert_eq!(ticket.after, [2]);
    assert!(!ticket.learn);
    assert!(kernel.take_staff_event().is_none());
    assert_eq!(kernel.characters.knows_spell(actor, 1), Some(true));
    let mut forged = ticket.clone();
    forged.learn = true;
    assert_eq!(
        kernel.confirm_staff_spellbook(&forged),
        Err(StaffError::Stale)
    );
    kernel.reject_staff_spellbook(&ticket).unwrap();
    assert_eq!(kernel.characters.knows_spell(actor, 1), Some(true));
    assert_eq!(kernel.character(actor).unwrap().revision(), old_revision);

    context.sequence += 1;
    assert!(kernel.prepare_player_forget_spell(context, 3, 1).unwrap());
    let Some(StaffEvent::SpellProposal(ticket)) = kernel.take_staff_event() else {
        panic!("expected second proposal")
    };
    kernel.confirm_staff_spellbook(&ticket).unwrap();
    assert!(matches!(
        kernel.take_staff_event(),
        Some(StaffEvent::Spellbook {
            learn: false,
            spell: 1,
            changed: true,
            ..
        })
    ));
    assert_eq!(kernel.characters.knows_spell(actor, 1), Some(false));
    assert_eq!(kernel.characters.knows_spell(actor, 2), Some(true));
    assert_eq!(
        kernel.character(actor).unwrap().revision(),
        old_revision + 1
    );
    context.sequence += 1;
    assert!(!kernel.prepare_player_forget_spell(context, 4, 1).unwrap());
    assert!(kernel.take_staff_event().is_none());
    assert_eq!(
        kernel.character(actor).unwrap().revision(),
        old_revision + 1
    );
}

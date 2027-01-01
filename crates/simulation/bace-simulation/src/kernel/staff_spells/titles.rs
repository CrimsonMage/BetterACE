//! ACE DeveloperCommands.HandleAddTitle/HandleAddAllTitles grant only to the issuer.
use super::*;
use crate::PlayerSnapshotOperation as Operation;
use bace_gameplay_api::{
    SessionId,
    staff::{StaffAction, StaffCommand, StaffPrivileges, StaffRegistration},
};
const BINDING: CharacterBinding = CharacterBinding {
    actor: EntityId(1),
    account: bace_types::AccountId(1),
    session: SessionId(7),
};
fn fixture(developer: bool) -> Kernel {
    let mut kernel = crate::kernel::magic_components_fixture::component_kernel(16);
    kernel
        .characters
        .register_native_services(
            BINDING.actor,
            bace_character::CharacterServiceState {
                titles: vec![33, 700],
                level: 1,
                total_experience: 0,
                enlightenment: 0,
                sanctuary: None,
                total_skill_credits: None,
            },
            bace_quests::ContractRegistry::restore(vec![]).unwrap(),
        )
        .unwrap();
    kernel
        .register_staff(StaffRegistration {
            binding: BINDING,
            privileges: StaffPrivileges {
                account_access: 4,
                developer,
                ..Default::default()
            },
        })
        .unwrap();
    kernel
}
fn submit(kernel: &mut Kernel, title: Option<u32>, sequence: u32) -> StaffEvent {
    let context = ActionContext {
        session: BINDING.session,
        actor: BINDING.actor,
        account: BINDING.account,
        sequence,
    };
    kernel
        .apply_staff_command(StaffCommand {
            token: u64::from(sequence),
            action: StaffAction::AddTitles {
                context,
                title,
                sudo: false,
            },
        })
        .unwrap();
    kernel.take_staff_event().unwrap()
}
fn resolve(kernel: &mut Kernel, ticket: StaffTitleTicket, committed: bool) -> Result<(), E> {
    kernel
        .apply_staff_command(StaffCommand {
            token: ticket.operation,
            action: StaffAction::TitlesResolved { ticket, committed },
        })
        .unwrap();
    let Some(StaffEvent::Outcome { result, .. }) = kernel.take_staff_event() else {
        panic!("missing outcome")
    };
    result
}
#[test]
fn developer_title_book_requires_an_exact_durable_receipt() {
    let mut k = fixture(true);
    let StaffEvent::TitleProposal(ticket) = submit(&mut k, Some(894), 1) else {
        panic!("missing proposal")
    };
    assert_eq!(ticket.after, [33, 700, 894]);
    assert!(k.read_player_snapshot(BINDING).is_err());
    assert!(
        k.read_player_operation_snapshot(BINDING, Operation::StaffSpell(1), ticket.before_revision)
            .is_err()
    );
    let snap = k
        .read_player_operation_snapshot(BINDING, Operation::StaffTitles(1), ticket.before_revision)
        .unwrap();
    assert_eq!(
        snap.character().native_services().unwrap().titles,
        [33, 700]
    );
    let mut altered = ticket.clone();
    altered.after.push(895);
    assert_eq!(resolve(&mut k, altered, true), Err(E::Stale));
    assert_eq!(resolve(&mut k, ticket.clone(), true), Ok(()));
    assert_eq!(resolve(&mut k, ticket.clone(), true), Err(E::Stale));
    assert_eq!(
        k.characters.native_services(BINDING.actor).unwrap().titles,
        [33, 700, 894]
    );
    for (sequence, title) in [(2, 894), (3, 0), (4, 895)] {
        assert!(matches!(
            submit(&mut k, Some(title), sequence),
            StaffEvent::Outcome { result: Ok(()), .. }
        ));
    }
    assert_eq!(
        k.characters.get(BINDING.actor).unwrap().revision(),
        ticket.before_revision + 1
    );
}
#[test]
fn all_titles_is_one_revision_and_storage_rejection_releases_the_reservation() {
    assert!(matches!(
        submit(&mut fixture(false), None, 1),
        StaffEvent::Outcome {
            result: Err(E::NotAuthorized),
            ..
        }
    ));
    let mut k = fixture(true);
    let StaffEvent::TitleProposal(t) = submit(&mut k, None, 1) else {
        panic!("missing proposal")
    };
    assert_eq!(resolve(&mut k, t, false), Err(E::Stale));
    assert_eq!(
        k.characters.native_services(BINDING.actor).unwrap().titles,
        [33, 700]
    );
    let StaffEvent::TitleProposal(t) = submit(&mut k, None, 2) else {
        panic!("missing proposal")
    };
    assert_eq!(t.after, (1..=894).collect::<Vec<_>>());
    assert_eq!(t.after_revision, t.before_revision + 1);
    assert_eq!(resolve(&mut k, t, true), Ok(()));
    assert!(matches!(
        submit(&mut k, None, 3),
        StaffEvent::Outcome { result: Ok(()), .. }
    ));
    assert_eq!(
        k.characters
            .native_services(BINDING.actor)
            .unwrap()
            .titles
            .len(),
        894
    );
}

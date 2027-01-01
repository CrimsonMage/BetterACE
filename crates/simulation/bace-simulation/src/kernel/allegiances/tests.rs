use super::*;
use bace_allegiance::AllegianceNode;
use bace_gameplay_api::social::SocialIdentity;
use bace_social::{SocialPreferences, SocialPresence};
use bace_types::AccountId;

fn node(id: u32, name: &str) -> AllegianceNode {
    AllegianceNode {
        character: EntityId(id),
        account: AccountId(id.into()),
        name: name.into(),
        gender: 1,
        heritage: 1,
        patron: None,
        monarch: EntityId(id),
        vassals: Vec::new(),
        rank: 1,
        followers: 0,
        level: 1,
        leadership: 0,
        loyalty: 0,
        sworn_at: 0,
        online_seconds: 1,
        may_pass_up: false,
        received_total: 0,
        tithed_total: 0,
        unclaimed: 0,
    }
}

#[test]
fn committed_oath_refreshes_both_clients_and_reports_success() {
    let mut kernel = Kernel::new(bace_world::World::default(), 16).unwrap();
    let vassal = node(1, "Traveling Vassal");
    let patron = node(2, "Local Patron");
    for node in [&vassal, &patron] {
        online(&mut kernel, node);
    }
    let patch = kernel
        .allegiances
        .registry
        .propose_swear(vassal, patron, 10, 100)
        .unwrap();
    kernel
        .allegiances
        .propose(EntityId(2), patch, Vec::new())
        .unwrap();
    assert!(kernel.take_social_event().is_none());
    let ticket = kernel.take_allegiance_proposal().unwrap();
    kernel.confirm_allegiance_committed(&ticket).unwrap();

    let events: Vec<_> = std::iter::from_fn(|| kernel.take_social_event()).collect();
    assert_eq!(events.len(), 4);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, SocialEvent::Allegiance {
        recipient: EntityId(1), profile, info_response: false,
    } if profile.monarch.as_ref().is_some_and(|m| m.actor == EntityId(2))))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, SocialEvent::Allegiance {
        recipient: EntityId(2), profile, info_response: false,
    } if profile.total_vassals == 1))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, SocialEvent::System {
        recipient: EntityId(1), text, chat_type: 0,
    } if text == "Local Patron has accepted your oath of Allegiance!"))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, SocialEvent::System {
        recipient: EntityId(2), text, chat_type: 0,
    } if text == "Traveling Vassal has sworn Allegiance to you."))
    );
}

fn online(kernel: &mut Kernel, node: &AllegianceNode) {
    kernel
        .social
        .directory
        .register(
            SocialPresence {
                identity: SocialIdentity {
                    character: node.character,
                    account: node.account,
                    name: node.name.clone(),
                },
                access: 0,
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
}

mod rewards;

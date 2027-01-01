//! ACE 47edade3 AdminCommands.HandleTeleto, HandleTeleToMe and HandleTeleReturn.
use super::*;
use bace_gameplay_api::{
    social::SocialEvent,
    staff::{StaffAction, StaffCommand, StaffTeleportKind as Kind},
};
use bace_interactions::{PortalAccess, PortalLinks};
use bace_social::{SocialPreferences, SocialPresence};

fn player(id: u32) -> CharacterBinding {
    CharacterBinding {
        actor: EntityId(id),
        account: AccountId(id.into()),
        session: SessionId(6 + u64::from(id)),
    }
}
pub(super) fn pair() -> Kernel {
    let mut world = World::default();
    world
        .register_scene(
            CellId(1),
            SyntheticScene::new(
                0.0,
                Aabb::new(Vec3::new(-100., -100., -1.), Vec3::new(100., 100., 100.)).unwrap(),
                vec![],
            )
            .unwrap(),
        )
        .unwrap();
    for id in [1, 2] {
        let body = Body::spawn_oriented(
            world.scene(CellId(1)).unwrap(),
            Vec3::new(0., (id - 1) as f32 * 5., 0.5),
            0.5,
            Capabilities {
                speed: 5.,
                jump_impulse: 5.,
            },
            0.,
            std::f32::consts::PI,
        )
        .unwrap();
        world
            .insert(Actor {
                id: EntityId(id),
                cell: CellId(1),
                body,
            })
            .unwrap();
        let pool = Some(VitalPool {
            current: 100,
            maximum: 100,
        });
        let combatant = Combatant::new(CombatantProfile {
            maximum_health: 100,
            melee_damage: 1,
            melee_range: 2.,
            attack_duration: 1.,
            strike_offsets: vec![0.5],
            player: true,
        })
        .unwrap()
        .with_resources(pool, pool)
        .unwrap();
        world.register_combatant(EntityId(id), combatant).unwrap();
    }
    let mut k = Kernel::with_gameplay_limits(world, 32, 2, 64).unwrap();
    k.set_social_epoch(100).unwrap();
    for id in [1, 2] {
        let binding = player(id);
        let rank = RankTable::new(&[0, 10]).unwrap();
        k.register_character(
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
        k.register_staff(StaffRegistration {
            binding,
            privileges: if id == 1 {
                registration(false).privileges
            } else {
                StaffPrivileges::default()
            },
        })
        .unwrap();
        k.register_portal_links(
            binding.actor,
            PortalLinks::new(0, &[], &[]).unwrap(),
            PortalAccess {
                level: 1,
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
        k.register_social_presence(
            SocialPresence {
                identity: bace_gameplay_api::social::SocialIdentity {
                    character: binding.actor,
                    account: binding.account,
                    name: if id == 1 { "Sentinel" } else { "Visitor" }.into(),
                },
                access: if id == 1 { 2 } else { 0 },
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
            SocialPreferences {
                // An old subscription cannot give an ordinary account Audit.
                channels: if id == 2 {
                    BTreeSet::from([4])
                } else {
                    BTreeSet::new()
                },
                ..Default::default()
            },
        )
        .unwrap();
    }
    while k.take_social_event().is_some() {}
    k
}

fn request(
    k: &mut Kernel,
    seq: u32,
    kind: Kind,
    other: CharacterBinding,
) -> Result<(), StaffError> {
    k.apply_staff_command(StaffCommand {
        token: seq.into(),
        action: StaffAction::PlayerTeleport {
            context: context(seq),
            other,
            expected_epoch: k.world().actor_state(EntityId(1)).unwrap().1.epoch(),
            kind,
            sudo: false,
        },
    })
    .unwrap();
    let Some(StaffEvent::Outcome { result, .. }) = k.take_staff_event() else {
        panic!("missing action result")
    };
    result
}

fn finish(k: &mut Kernel, who: u32, sequence: u32) {
    let ticket = k.take_portal_proposal().unwrap();
    let binding = player(who);
    k.confirm_portal_committed(&bace_simulation::PortalServiceReceipt {
        operation: ticket.operation,
        actor: ticket.actor,
        after_revision: ticket.after_revision,
        revisions: ticket
            .participants
            .iter()
            .map(|&(id, _, after)| (id, after))
            .collect(),
    })
    .unwrap();
    for _ in 0..4 {
        k.step().unwrap();
    }
    let epoch = k.world().actor_state(binding.actor).unwrap().1.epoch();
    k.mark_portal_destination_ready(binding.actor, ticket.operation, epoch)
        .unwrap();
    k.acknowledge_portal_ready(
        ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence,
        },
        ticket.operation,
        epoch,
    )
    .unwrap();
}

#[test]
fn sentinel_bring_and_return_require_the_right_binding_and_a_durable_receipt() {
    let mut k = pair();
    let other = player(2);
    let mut stale = other;
    stale.session = SessionId(900);
    assert_eq!(
        request(&mut k, 1, Kind::BringPlayer, stale),
        Err(StaffError::MissingTarget)
    );
    assert_eq!(
        request(&mut k, 2, Kind::ReturnPlayer, other),
        Err(StaffError::MissingTarget)
    );
    request(&mut k, 3, Kind::BringPlayer, other).unwrap();
    let rejected = k.take_portal_proposal().unwrap();
    k.reject_portal_proposal(rejected.operation).unwrap();
    assert!(k.portal_links(other.actor).unwrap().position(27).is_none());
    assert!(k.take_social_event().is_none());
    request(&mut k, 4, Kind::BringPlayer, other).unwrap();
    assert_eq!(
        k.world().actor_state(other.actor).unwrap().1.position().y,
        5.
    );
    finish(&mut k, 2, 1);
    assert_eq!(
        k.world().actor_state(other.actor).unwrap().1.position().y,
        0.
    );
    assert_eq!(
        k.portal_links(other.actor)
            .unwrap()
            .position(27)
            .unwrap()
            .origin[1],
        5.
    );
    assert!(
        matches!(k.take_social_event(), Some(SocialEvent::System {recipient, text, chat_type:0})
        if recipient==EntityId(1) && text=="Teleported player to your location.")
    );
    assert!(
        matches!(k.take_social_event(),Some(SocialEvent::System{recipient,text,chat_type:7}) if recipient==other.actor && text=="Sentinel has teleported you.")
    );
    assert!(
        matches!(k.take_social_event(),Some(SocialEvent::Chat{accepted,recipients,..}) if accepted.text=="Sentinel has teleported Visitor to them." && recipients==[EntityId(1)])
    );
    request(&mut k, 5, Kind::ReturnPlayer, other).unwrap();
    finish(&mut k, 2, 2);
    assert_eq!(
        k.world().actor_state(other.actor).unwrap().1.position().y,
        5.
    );
    assert!(k.portal_links(other.actor).unwrap().position(27).is_none());
    assert_eq!(
        request(&mut k, 6, Kind::ReturnPlayer, other),
        Err(StaffError::MissingTarget)
    );
}

#[test]
fn sentinel_teleto_reads_online_pose_and_cannot_inject_an_arbitrary_destination() {
    let mut k = pair();
    let destination = prepared(&k);
    assert_eq!(
        k.staff_teleport(
            context(1),
            EntityId(1),
            destination.destination,
            destination.expected_epoch,
            Kind::ToPlayer,
            false
        ),
        Err(StaffError::NotAuthorized)
    );
    request(&mut k, 2, Kind::ToPlayer, player(2)).unwrap();
    assert!(k.take_social_event().is_none());
    finish(&mut k, 1, 3);
    assert!(
        matches!(k.take_social_event(), Some(SocialEvent::System {recipient, text, chat_type:0})
        if recipient==EntityId(1) && text.starts_with("Teleported to 0x00000001"))
    );
    assert!(
        matches!(k.take_social_event(), Some(SocialEvent::Chat {accepted, wire:bace_gameplay_api::social::ChatDelivery::LegacyChannel(4), recipients})
        if accepted.text.starts_with("Sentinel teleported to 0x00000001") && recipients==[EntityId(1)])
    );
    assert!(k.take_social_event().is_none());
    assert_eq!(
        k.world().actor_state(EntityId(1)).unwrap().1.position().y,
        5.
    );
    assert!(k.portal_links(EntityId(1)).unwrap().position(27).is_none());
}

fn position_request(
    k: &mut Kernel,
    sequence: u32,
    kind: bace_gameplay_api::staff::StaffPositionKind,
    slot: u16,
) -> Result<(), StaffError> {
    k.apply_staff_command(StaffCommand {
        token: sequence.into(),
        action: StaffAction::Position {
            context: context(sequence),
            kind,
            slot,
            expected_epoch: k.world().actor_state(EntityId(1)).unwrap().1.epoch(),
            sudo: false,
        },
    })
    .unwrap();
    let Some(StaffEvent::Outcome { result, .. }) = k.take_staff_event() else {
        panic!("missing action result")
    };
    result
}

fn commit_save(k: &mut Kernel, slot: u16) {
    use bace_simulation::PortalServiceEffect;
    let ticket = k.take_portal_proposal().unwrap();
    let link = match &ticket.effect {
        PortalServiceEffect::Link(link) => link,
        PortalServiceEffect::Sanctuary { link, stamina, .. } => {
            assert_eq!(stamina.before, stamina.after);
            link
        }
        _ => panic!("save must never move the caller"),
    };
    assert_eq!(link.position_slot, slot);
    assert_eq!(link.after.cell, 1);
    assert_eq!(link.after.origin, [0., 0., 0.5]);
    assert_eq!(
        k.portal_links(EntityId(1)).unwrap().position(slot),
        link.before
    );
    assert!(k.take_social_event().is_none());
    k.confirm_portal_committed(&bace_simulation::PortalServiceReceipt {
        operation: ticket.operation,
        actor: ticket.actor,
        after_revision: ticket.after_revision,
        revisions: vec![(ticket.actor, ticket.after_revision)],
    })
    .unwrap();
    k.step().unwrap();
    assert_eq!(
        k.portal_links(EntityId(1)).unwrap().position(slot),
        Some(link.after)
    );
}

#[test]
fn sentinel_quick_saves_are_receipt_gated_and_separate_from_staff_return() {
    use bace_gameplay_api::staff::StaffPositionKind::{Home, Save, TeleType};
    let mut k = pair();
    assert_eq!(
        position_request(&mut k, 1, Home, 25),
        Err(StaffError::MissingTarget)
    );
    assert_eq!(
        position_request(&mut k, 2, Save, 27),
        Err(StaffError::Invalid)
    );
    assert_eq!(
        position_request(&mut k, 3, Home, 1),
        Err(StaffError::Invalid)
    );
    assert_eq!(
        position_request(&mut k, 4, TeleType, 1),
        Err(StaffError::NotAuthorized)
    );
    position_request(&mut k, 5, Save, 25).unwrap();
    let failed = k.take_portal_proposal().unwrap();
    k.reject_portal_proposal(failed.operation).unwrap();
    assert!(k.portal_links(EntityId(1)).unwrap().position(25).is_none());
    position_request(&mut k, 6, Save, 25).unwrap();
    commit_save(&mut k, 25);
    request(&mut k, 7, Kind::ToPlayer, player(2)).unwrap();
    finish(&mut k, 1, 8);
    assert_eq!(
        k.world().actor_state(EntityId(1)).unwrap().1.position().y,
        5.
    );
    while k.take_social_event().is_some() {}
    position_request(&mut k, 9, Home, 25).unwrap();
    assert!(k.take_social_event().is_none());
    finish(&mut k, 1, 10);
    assert_eq!(
        k.world().actor_state(EntityId(1)).unwrap().1.position().y,
        0.
    );
    assert!(
        matches!(k.take_social_event(), Some(SocialEvent::System {text, chat_type:0,..}) if text=="Recalling to Save9")
    );
    assert!(
        matches!(k.take_social_event(),Some(SocialEvent::Chat{accepted,..}) if accepted.text.starts_with("Sentinel teleported to "))
    );
    let links = k.portal_links(EntityId(1)).unwrap();
    assert!(links.position(25).is_some());
    assert!(links.position(4).is_none());
    assert!(links.position(27).is_none());
}

#[test]
fn staff_save_without_a_number_sets_sanctuary_once_and_developer_can_read_it() {
    use bace_gameplay_api::staff::StaffPositionKind::{Save, TeleType};
    let mut k = pair();
    k.register_npc_character_services(
        EntityId(1),
        bace_character::CharacterServiceState {
            level: 1,
            total_experience: 0,
            titles: vec![],
            enlightenment: 0,
            sanctuary: None,
            total_skill_credits: None,
        },
        bace_quests::ContractRegistry::restore(vec![]).unwrap(),
    )
    .unwrap();
    for sequence in 1..=2 {
        position_request(&mut k, sequence, Save, 4).unwrap();
        commit_save(&mut k, 4);
    }
    assert_eq!(
        k.npc_character_services(EntityId(1))
            .unwrap()
            .sanctuary
            .unwrap()
            .cell,
        Some(CellId(1))
    );
    k.refresh_staff(registration(true)).unwrap();
    position_request(&mut k, 3, TeleType, 4).unwrap();
    finish(&mut k, 1, 4);
    assert!(
        matches!(k.take_social_event(), Some(SocialEvent::System {text, chat_type:0,..}) if text.starts_with("Location 00000001 [0 0 "))
    );
}

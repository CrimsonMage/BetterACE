use super::*;
use bace_character::{
    CharacterLevelTable, CharacterProgression, CharacterServiceState, LuminanceState,
    ProgressionTables, RankTable,
};
use bace_entity::{Combatant, CombatantProfile, EntityProperties, PropertyFamily, PropertyValue};
use bace_gameplay_api::{CharacterBinding, SessionId};
use std::sync::Arc;

fn profile(player: bool) -> CombatantProfile {
    CombatantProfile {
        maximum_health: 100,
        melee_damage: 1,
        melee_range: 1.,
        attack_duration: 1.,
        strike_offsets: vec![0.5],
        player,
    }
}
fn quality(k: &mut Kernel, actor: EntityId, key: u32, value: i32) {
    let mut props = EntityProperties::new(8).unwrap();
    let change = props
        .propose(PropertyFamily::Int, key, Some(PropertyValue::Int(value)))
        .unwrap();
    props.adopt(change).unwrap();
    k.world.register_properties(actor, props).unwrap();
}
fn setup() -> Kernel {
    setup_with_fellow(true)
}
fn setup_with_fellow(entered: bool) -> Kernel {
    let mut k = crate::synthetic_scenario(4, 0).unwrap();
    k.set_social_epoch(1_700_000_000).unwrap();
    k.configure_social_experience(Arc::new(
        CharacterLevelTable::prepare(vec![0, 0, 1_000_000], vec![0; 3]).unwrap(),
    ))
    .unwrap();
    let rank = RankTable::new(&[0, 1]).unwrap();
    let tables = Arc::new(ProgressionTables {
        attributes: rank.clone(),
        vitals: rank.clone(),
        trained_skills: rank.clone(),
        specialized_skills: rank,
    });
    let mut nodes = vec![node(1, "Vassal"), node(2, "Patron"), node(3, "Monarch")];
    for n in nodes.iter().chain([&node(4, "Fellow")]) {
        let actor = n.character;
        online(&mut k, n);
        k.world
            .register_combatant(
                actor,
                Combatant::new(profile(true))
                    .unwrap()
                    .with_resources(
                        Some(bace_entity::VitalPool {
                            current: 50,
                            maximum: 50,
                        }),
                        Some(bace_entity::VitalPool {
                            current: 50,
                            maximum: 50,
                        }),
                    )
                    .unwrap(),
            )
            .unwrap();
        let character = CharacterProgression::new(&[], tables.clone(), 0, 3)
            .unwrap()
            .with_luminance(LuminanceState {
                available: 0,
                maximum: if actor.0 == 1 { 40 } else { 1000 },
            })
            .unwrap();
        k.register_character(
            CharacterBinding {
                actor,
                session: SessionId(actor.0.into()),
                account: n.account,
            },
            character,
        )
        .unwrap();
        k.register_character_ui(
            CharacterBinding {
                actor,
                session: SessionId(actor.0.into()),
                account: n.account,
            },
            crate::OwnedUiState {
                state: Default::default(),
                known_spells: vec![],
                component_templates: vec![],
                entered: actor.0 != 4 || entered,
            },
        )
        .unwrap();
        k.register_npc_character_services(
            actor,
            CharacterServiceState {
                level: 1,
                total_experience: 0,
                total_skill_credits: None,
                titles: vec![],
                enlightenment: 0,
                sanctuary: None,
            },
            bace_quests::ContractRegistry::restore(vec![]).unwrap(),
        )
        .unwrap();
    }
    quality(&mut k, EntityId(1), 234, 1);
    for n in &mut nodes {
        let id = n.character.0;
        n.monarch = EntityId(3);
        n.may_pass_up = true;
        n.followers = id - 1;
        n.patron = (id < 3).then_some(EntityId(id + 1));
        if id > 1 {
            n.vassals.push(EntityId(id - 1));
        }
    }
    k.register_allegiances(
        AllegianceRegistry::restore(
            nodes,
            vec![bace_allegiance::AllegianceMetadata::new(
                EntityId(3),
                0x80000001,
            )],
            0,
            32,
        )
        .unwrap(),
        0.,
    )
    .unwrap();
    let mut fellows =
        bace_fellowship::Fellowship::new(1, "Team".into(), EntityId(1), true).unwrap();
    fellows.join(EntityId(4)).unwrap();
    k.fellowships.register(fellows).unwrap();
    k
}
fn spawn_creature(k: &mut Kernel, xp: i32) -> EntityId {
    let victim = EntityId(5);
    k.spawn_npc(
        victim,
        crate::NpcBlueprint {
            cell: bace_types::CellId(0x10001),
            position: bace_geometry::Vec3::new(-495., -495., 0.5),
            radius: 0.5,
            capabilities: bace_motion::Capabilities {
                speed: 1.,
                jump_impulse: 1.,
            },
            combat: profile(false),
            visual_range: 10.,
            think_interval: 1,
            corpse_template: 21,
            xp_override: Some(xp),
            loot: vec![],
            death_animation_ticks: 1,
            respawn_ticks: 1000,
            corpse_decay_ticks: 1000,
        },
    )
    .unwrap();
    victim
}
fn stage(k: &mut Kernel, xp: i32, suppressed: bool) -> crate::DeathProposal {
    let victim = spawn_creature(k, xp);
    quality(k, victim, 332, 202);
    k.supply_loot_random(&[0.5]).unwrap();
    let target = k.world.combatant_mut(victim).unwrap();
    target.damage_from(EntityId(99), 50).unwrap();
    target.damage_from(EntityId(1), 50).unwrap();
    let event = crate::CombatEvent::Damage {
        death_blow: None,
        attacker: Some(EntityId(1)),
        target: victim,
        target_incarnation: target.incarnation(),
        amount: 50,
        current: 0,
        maximum: 100,
        killed: true,
        revision: target.revision(),
    };
    assert!(k.population.ingest(
        event,
        &k.world,
        &mut k.characters,
        1,
        (true, suppressed),
        |id| k.social.directory.presence(id).is_some_and(|p| p.olthoi)
    ));
    k.stage_pve_shared_rewards().unwrap();
    k.tick = 2;
    k.population.maintain(&mut k.world, k.tick);
    k.take_death_proposal().unwrap()
}

#[test]
fn kill_shares_then_passes_up_and_only_commits_luminance_on_exact_receipt() {
    let mut k = setup();
    let p = stage(&mut k, 80_000, false);
    let ticket = p.social.unwrap();
    // ACE Creature_Death / Player_Xp: half damage, 5% aug and .75 two-member XP.
    // GDLE direct patron .5*.5, indirect monarch .16*.16. No XP deducted from vassal.
    // Luminance 101 * 1.05 rounds to 106 then splits evenly, capped per recipient.
    let mut bad = ticket.clone();
    bad.luminance.get_mut(&EntityId(4)).unwrap().after.available += 1;
    assert!(
        k.confirm_shared_death_committed(p.operation, EntityId(6), &[], &p.experience_state, &bad)
            .is_err()
    );
    assert!(k.peek_experience_event().is_none());
    assert_eq!(k.character(EntityId(1)).unwrap().revision(), 3);
    assert_eq!(
        k.character(EntityId(4))
            .unwrap()
            .luminance()
            .unwrap()
            .available,
        0
    );
    k.confirm_shared_death_committed(p.operation, EntityId(6), &[], &p.experience_state, &ticket)
        .unwrap();
    for (id, xp, lum) in [
        (1, 31_500, Some(40)),
        (2, 7875, None),
        (3, 201, None),
        (4, 31_500, Some(53)),
    ] {
        let event = k.take_experience_event().unwrap();
        assert_eq!(
            (event.actor, event.after.total, event.available_luminance),
            (EntityId(id), xp, lum)
        );
        let player = k.character(EntityId(id)).unwrap();
        assert_eq!(player.available_experience(), xp);
        assert_eq!(player.luminance().unwrap().available, lum.unwrap_or(0));
        assert_eq!(player.revision(), 4);
    }
    let patron = k.allegiances.registry.node(EntityId(2)).unwrap();
    assert_eq!(
        (patron.received_total, patron.tithed_total, patron.unclaimed),
        (7875, 201, 0)
    );
    assert!(
        k.confirm_shared_death_committed(
            p.operation,
            EntityId(6),
            &[],
            &p.experience_state,
            &ticket
        )
        .is_err()
    );
}

#[test]
fn zero_xp_kill_can_advance_only_luminance_but_suppressed_zone_grants_neither() {
    for suppressed in [false, true] {
        let mut k = setup();
        let p = stage(&mut k, if suppressed { 80_000 } else { 0 }, suppressed);
        let ticket = p.social.unwrap();
        k.confirm_shared_death_committed(
            p.operation,
            EntityId(6),
            &[],
            &p.experience_state,
            &ticket,
        )
        .unwrap();
        let source = k.character(EntityId(1)).unwrap();
        assert_eq!(source.available_experience(), 0);
        assert_eq!(source.revision(), if suppressed { 3 } else { 4 });
        assert_eq!(
            source.luminance().unwrap().available,
            if suppressed { 0 } else { 40 }
        );
    }
}

#[test]
fn strongest_trinket_combines_additively_with_augmentation_before_fellowship() {
    use bace_magic::{
        EnchantmentEntry, EnchantmentMetadata, EnchantmentRegistry, EnchantmentSpec, MagicSchool,
    };
    let mut k = setup();
    let buff = |spell, power, stat_type, value| EnchantmentEntry {
        spell,
        caster: 1,
        school: MagicSchool::Creature,
        spec: EnchantmentSpec {
            category: 615,
            power,
            duration: 5.,
            layer: 1,
            stat_type,
            stat_key: 0,
            value,
            beneficial: true,
            set_id: None,
        },
        start_time: 0.,
        is_set_spell: false,
        is_level8_aura: false,
        metadata: EnchantmentMetadata::default(),
    };
    k.register_magic_registry(
        EntityId(1),
        EnchantmentRegistry::restore(
            8,
            0,
            vec![buff(1, 10, 0x8000, 0.50), buff(2, 20, 0x4000, 1.20)],
        )
        .unwrap(),
        true,
    )
    .unwrap();
    let p = stage(&mut k, 80_000, false);
    let ticket = p.social.unwrap();
    // ACE GetXPBonus chooses power 20 and subtracts one. The source multiplier is
    // 1.25, never 1.05 * 1.20. The recipient doesn't reapply either bonus.
    let fellow = EntityId(4);
    assert_eq!(ticket.luminance[&fellow].requested, 63);
    assert_eq!(
        ticket
            .player_changes
            .iter()
            .find(|(actor, _)| *actor == fellow)
            .unwrap()
            .1
            .credited,
        37_500
    );
}

#[test]
fn offline_patron_redeems_exactly_once_on_login_without_second_passup() {
    use bace_gameplay_api::social::{EarnedExperience, RewardSharing, RewardXpKind};
    let mut k = setup();
    let patron = EntityId(2);
    let monarch = EntityId(3);
    k.social.directory.unregister(patron).unwrap();
    k.prepare_shared_experience(EarnedExperience {
        source: EntityId(1),
        amount: 40_000,
        kind: RewardXpKind::Quest,
        sharing: RewardSharing {
            fellowship: false,
            allegiance: true,
        },
    })
    .unwrap();
    let ticket = k.take_allegiance_proposal().unwrap();
    assert_eq!(ticket.player_changes.len(), 1);
    k.confirm_allegiance_committed(&ticket).unwrap();
    assert_eq!(
        k.allegiances.registry.node(patron).unwrap().unclaimed,
        10_000
    );
    assert_eq!(k.character(patron).unwrap().available_experience(), 0);

    online(&mut k, &node(2, "Patron"));
    let redeemed = k
        .prepare_allegiance_login_experience(patron)
        .unwrap()
        .unwrap();
    assert_eq!(k.take_allegiance_proposal().unwrap(), redeemed);
    k.confirm_allegiance_committed(&redeemed).unwrap();
    assert!(k.confirm_allegiance_committed(&redeemed).is_err());
    assert!(
        k.prepare_allegiance_login_experience(patron)
            .unwrap()
            .is_none()
    );
    assert_eq!(k.character(patron).unwrap().available_experience(), 10_000);
    assert_eq!(k.allegiances.registry.node(patron).unwrap().unclaimed, 0);
    assert_eq!(
        k.allegiances.registry.node(monarch).unwrap().received_total,
        0
    );
    assert_eq!(k.character(monarch).unwrap().available_experience(), 0);
}

#[test]
fn developer_luminance_waits_for_exact_receipt_and_never_shares_or_awards_xp() {
    use bace_gameplay_api::{
        ActionContext,
        staff::{StaffPrivileges, StaffRegistration},
    };
    let mut k = setup();
    let target = EntityId(1);
    let context = ActionContext {
        actor: EntityId(2),
        account: AccountId(2),
        session: SessionId(2),
        sequence: 1,
    };
    k.register_staff(StaffRegistration {
        binding: CharacterBinding {
            actor: context.actor,
            account: context.account,
            session: context.session,
        },
        privileges: StaffPrivileges {
            account_access: 5,
            admin: true,
            ..Default::default()
        },
    })
    .unwrap();
    k.staff_grant_luminance(context, target, 1_100, 77, false)
        .unwrap();
    let ticket = k.take_allegiance_proposal().unwrap();
    assert_eq!(ticket.luminance[&target].requested, 1100);
    assert_eq!(ticket.player_changes.len(), 1);
    assert!(ticket.patch.nodes.is_empty() && ticket.credits.is_empty());
    assert!(k.take_staff_event().is_none());
    assert!(k.take_social_event().is_none());
    let mut wrong = ticket.clone();
    wrong.luminance.clear();
    assert!(k.confirm_allegiance_committed(&wrong).is_err());
    assert_eq!(
        k.character(target).unwrap().luminance().unwrap().available,
        0
    );
    k.confirm_allegiance_committed(&ticket).unwrap();
    let update = k.take_experience_event().unwrap();
    assert_eq!(update.available_luminance, Some(40));
    assert!(!update.update_properties);
    assert_eq!(update.before, update.after);
    assert!(k.take_experience_event().is_none());
    let events = std::iter::from_fn(|| k.take_social_event()).collect::<Vec<_>>();
    assert!(events.iter().any(|e|matches!(e, SocialEvent::System{recipient, text, chat_type:13} if *recipient == context.actor && text == "1,100 luminance granted.")));
    assert!(events.iter().any(|e|matches!(e, SocialEvent::Chat{accepted,..} if accepted.text == "Patron granted 1,100 luminance to Vassal.")));
    assert!(
        k.staff_grant_luminance(
            ActionContext {
                sequence: 2,
                ..context
            },
            target,
            5,
            78,
            false
        )
        .is_err()
    );
    assert!(k.take_allegiance_proposal().is_none());
}

#[test]
fn olthoi_contributors_cannot_funnel_xp_or_luminance_to_fellows_or_patrons() {
    let mut k = setup();
    let mut presence = k.social.directory.presence(EntityId(1)).unwrap().clone();
    presence.olthoi = true;
    k.social.directory.update_presence(presence).unwrap();
    let p = stage(&mut k, 80_000, false);
    let ticket = p.social.unwrap();
    assert!(ticket.luminance.is_empty() && ticket.credits.is_empty());
    assert!(ticket.item_experience.is_empty() && ticket.patch.nodes.is_empty());
    k.confirm_shared_death_committed(p.operation, EntityId(6), &[], &p.experience_state, &ticket)
        .unwrap();
    assert!(k.take_experience_event().is_none());
    for id in 1..=4 {
        let player = k.character(EntityId(id)).unwrap();
        assert_eq!(player.available_experience(), 0);
        assert_eq!(player.luminance().unwrap().available, 0);
    }
}

// ACE Fellowship.SplitLuminance divides by full membership before the
// WithinRange filter. Player.MaxRadarRange_Outdoors is inclusive at 75.
#[test]
fn fellowship_radar_uses_accepted_two_dimensional_positions_and_entry_fences() {
    let source = EntityId(1);
    let fellow = EntityId(4);
    let k = setup_with_fellow(false);
    let awards = [(source, 21)];
    let credits = k.kill_luminance(&awards).unwrap();
    assert_eq!(credits.len(), 1);
    assert_eq!(credits[&source].after.available, 10);
    let mut k = setup();
    let (cell, pose) = k.world.actor_state(source).unwrap();
    let origin = pose.position();
    for (distance, eligible) in [(75., true), (75.01, false)] {
        k.world
            .teleport(
                fellow,
                cell,
                origin + bace_geometry::Vec3::new(distance, 0., 0.),
            )
            .unwrap();
        let credits = k.kill_luminance(&awards).unwrap();
        assert_eq!(credits[&source].after.available, 10);
        assert_eq!(credits.contains_key(&fellow), eligible);
    }
}

#[test]
fn portal_transit_on_either_end_hides_peer_without_redistributing_share() {
    let source = EntityId(1);
    let fellow = EntityId(4);
    for actor in [source, fellow] {
        let mut k = setup();
        let epoch = k.world.actor_state(actor).unwrap().1.epoch();
        k.world.begin_portal_transit(&[(actor, epoch)], 42).unwrap();
        let mut candidates = Vec::new();
        k.world
            .visibility_candidates(source, &mut candidates, 16)
            .unwrap();
        assert!(!candidates.iter().any(|c| c.entity == fellow));
        let awards = [(source, 21)];
        let credits = k.kill_luminance(&awards).unwrap();
        assert_eq!(credits.len(), 1);
        assert_eq!(credits[&source].after.available, 10);
        k.world.finish_portal_transit(actor, 42).unwrap();
        assert_eq!(
            k.kill_luminance(&awards).unwrap()[&fellow].after.available,
            10
        );
    }
}

#[test]
fn npc_audience_filters_membership_login_and_thirty_metre_range() {
    use bace_gameplay_api::{NpcContext, NpcOperation, NpcTextKind as Text};
    let source = EntityId(1);
    let snapshot = |k: &Kernel, kind, target| {
        let mut notice = crate::NpcNotification {
            audience: None,
            context: NpcContext {
                source,
                target,
                operation: 1,
            },
            operation: NpcOperation::Text {
                kind,
                text: "hi".into(),
                extent: 0.0,
            },
        };
        k.bind_npc_audience(&mut notice);
        notice
            .audience
            .unwrap()
            .iter()
            .map(|b| b.actor.0)
            .collect::<Vec<_>>()
    };
    let k = setup_with_fellow(false);
    assert_eq!(snapshot(&k, Text::FellowTell, Some(source)), [1]);
    assert_eq!(snapshot(&k, Text::World, None), [1, 2, 3]);
    let mut k = setup();
    assert_eq!(snapshot(&k, Text::FellowBroadcast, Some(source)), [1, 4]);
    assert!(snapshot(&k, Text::FellowTell, Some(EntityId(3))).is_empty());
    assert!(snapshot(&k, Text::Admin, None).is_empty());
    let (cell, pose) = k.world.actor_state(source).unwrap();
    let origin = pose.position();
    for (distance, included) in [(30.0, true), (30.01, false)] {
        k.world
            .teleport(
                EntityId(4),
                cell,
                origin + bace_geometry::Vec3::new(distance, 0., 0.),
            )
            .unwrap();
        assert_eq!(snapshot(&k, Text::Act, None).contains(&4), included);
    }
}

// ACE 47edade3 EmoteManager.LockFellow, StampFellowQuest, InqFellowQuest
// and UpdateFellowQuest all address the target's current fellowship.
#[test]
fn npc_fellowship_stamp_is_shared_and_lock_updates_all_members() {
    use bace_content::{Emote, EmoteAction};
    use bace_emotes::{NativeLimits, NativeProgram, NativeTrigger};
    use bace_gameplay_api::social::SocialEvent;
    let mut k = setup();
    k.configure_npc_services_with_quests(
        Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
        1000,
        vec![(
            "flag".into(),
            bace_quests::QuestDefinition::new("flag", 30, -1),
        )],
    )
    .unwrap();
    let action = |code, key: &str| EmoteAction {
        r#type: code,
        message: Some(key.into()),
        ..Default::default()
    };
    let set = |category, quest: Option<&str>, actions| Emote {
        category,
        quest: quest.map(str::to_owned),
        actions,
        probability: 1.,
        ..Default::default()
    };
    let invoke = |k: &mut Kernel, source, target, actions, branches: Vec<Emote>| {
        let mut sets = vec![set(7, None, actions)];
        sets.extend(branches);
        k.register_native_npc(
            EntityId(source),
            Arc::new(NativeProgram::prepare(sets, NativeLimits::default()).unwrap()),
            3.,
        )
        .unwrap();
        assert!(
            k.start_npc_emote(
                EntityId(source),
                Some(EntityId(target)),
                NativeTrigger {
                    category: 7,
                    ..Default::default()
                },
                [source as u8; 16],
                source.into(),
                false
            )
            .unwrap()
        );
        for _ in 0..4 {
            assert_eq!(k.step_native_npcs(), vec![]);
        }
        assert!(k.take_npc_proposal().is_none());
    };
    k.fellowships
        .groups
        .get_mut(&1)
        .unwrap()
        .change_openness(EntityId(1), true)
        .unwrap();
    let capacity = k.social.capacity;
    k.social.capacity = 0;
    invoke(
        &mut k,
        2,
        4,
        vec![action(66, ""), action(61, "flag")],
        vec![],
    );
    assert!(k.fellowships.groups[&1].locked());
    assert!(!k.fellowships.groups[&1].open());
    assert_eq!(k.fellowships.quests[&1].get("flag").unwrap().completions, 1);
    assert!(k.take_social_event().is_none());
    k.social.capacity = capacity;
    invoke(
        &mut k,
        3,
        1,
        vec![action(58, "flag"), action(60, "flag")],
        vec![
            set(12, Some("flag"), vec![action(61, "seen")]),
            set(13, Some("flag"), vec![action(61, "denied")]),
        ],
    );
    let shared = &k.fellowships.quests[&1];
    for name in ["seen", "denied", "flag"] {
        assert_eq!(
            shared
                .get(name)
                .unwrap_or_else(|| panic!("{name} missing"))
                .completions,
            1
        );
        for member in [EntityId(1), EntityId(4)] {
            assert!(k.npc_quest(member, name).is_none());
        }
    }
    let Some(SocialEvent::Fellowship {
        recipients,
        snapshot,
        announce_lock: true,
    }) = k.take_social_event()
    else {
        panic!("missing lock refresh")
    };
    assert_eq!(recipients, [EntityId(1), EntityId(4)]);
    assert!(snapshot.locked && !snapshot.open);
    assert_eq!(snapshot.locks, [("Undefined".into(), 1000, 1)]);
    assert!(k.take_social_event().is_none());
    k.fellowships.disband(1).unwrap();
    assert!(k.fellowships.quests.is_empty());
}

// ACE 47edade3 EmoteManager.InqYesNo and Confirmation_YesNo.ProcessConfirmation.
#[test]
fn npc_question_is_bound_to_one_player_and_restarts_the_keyed_branch_once() {
    use bace_content::{Emote, EmoteAction};
    use bace_emotes::{NativeProgram, NativeTrigger};
    use bace_gameplay_api::social::{SocialError, SocialEvent};
    for answer in [Some(true), Some(false), None] {
        let mut k = setup();
        k.seed_npc_ticket_epoch(1).unwrap();
        k.configure_npc_services_without_catalogs(
            Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1000,
        )
        .unwrap();
        let branch = |category, stamp: &str| Emote {
            category,
            quest: Some("choice".into()),
            probability: 1.,
            actions: vec![EmoteAction {
                r#type: 61,
                message: Some(stamp.into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let ask = Emote {
            category: 7,
            probability: 1.,
            actions: vec![
                EmoteAction {
                    r#type: 75,
                    message: Some("choice".into()),
                    test_string: Some("Accept?".into()),
                    ..Default::default()
                },
                EmoteAction {
                    // Keep the source busy while the fast reply arrives.
                    r#type: 10,
                    delay: 1.0,
                    message: Some("Waiting".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        k.register_native_npc(
            EntityId(2),
            Arc::new(
                NativeProgram::prepare(
                    vec![ask, branch(22, "yes"), branch(23, "no")],
                    Default::default(),
                )
                .unwrap(),
            ),
            3.,
        )
        .unwrap();
        let actor = EntityId(1);
        assert!(
            k.start_npc_emote(
                EntityId(2),
                Some(actor),
                NativeTrigger {
                    category: 7,
                    ..Default::default()
                },
                [9; 16],
                1,
                false
            )
            .unwrap()
        );
        for _ in 0..3 {
            assert!(k.step_native_npcs().is_empty());
        }
        let Some(SocialEvent::NpcQuestion {
            binding,
            token,
            text: Some(text),
        }) = k.take_social_event()
        else {
            panic!("missing prompt")
        };
        assert_eq!(binding.actor, actor);
        assert_eq!(text, "Accept?");
        assert!(k.take_npc_proposal().is_none());
        assert_eq!(
            k.answer_npc_question(EntityId(4), token, true),
            Err(SocialError::Stale)
        );
        assert_eq!(
            k.answer_npc_question(actor, token + 1, true),
            Err(SocialError::Stale)
        );
        if let Some(accept) = answer {
            let request = bace_gameplay_api::social::SocialRequest::AnswerNpc {
                token,
                accepted: accept,
            };
            let context = bace_gameplay_api::ActionContext {
                actor,
                account: binding.account,
                session: binding.session,
                sequence: 1,
            };
            assert_eq!(
                k.request_social(context, request.clone()),
                Err(SocialError::Busy)
            );
            assert!(k.take_social_outcome().unwrap().retryable);
            k.tick += 60;
            for _ in 0..3 {
                assert!(k.step_native_npcs().is_empty());
            }
            // The original token and reliable sequence must still be usable.
            k.request_social(context, request).unwrap();
            assert_eq!(k.take_social_outcome().unwrap().result, Ok(()));
            for _ in 0..3 {
                assert!(k.step_native_npcs().is_empty());
            }
        } else {
            k.tick += 900;
            k.flush_npc_questions();
            assert_eq!(
                k.take_social_event(),
                Some(SocialEvent::NpcQuestion {
                    binding,
                    token,
                    text: None
                })
            );
        }
        assert_eq!(
            k.answer_npc_question(actor, token, true),
            Err(SocialError::Stale)
        );
        let registry = &k.fellowships.quests[&1];
        assert_eq!(registry.get("yes").is_some(), answer == Some(true));
        assert_eq!(registry.get("no").is_some(), answer == Some(false));
    }
}

#[test]
fn accepted_speech_and_direct_tell_select_only_the_matching_npc_set() {
    use bace_content::{Emote, EmoteAction};
    use bace_emotes::NativeProgram;
    use bace_gameplay_api::social::{SocialEvent, SocialRequest};
    let mut k = setup();
    k.seed_npc_ticket_epoch(1).unwrap();
    k.configure_npc_services_without_catalogs(
        Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
        1000,
    )
    .unwrap();
    let source = spawn_creature(&mut k, 1);
    let actor = EntityId(1);
    let branch = |category, stamp: &str| Emote {
        category,
        quest: Some("hello".into()),
        probability: 1.,
        actions: vec![EmoteAction {
            r#type: 61,
            message: Some(stamp.into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut props = EntityProperties::new(8).unwrap();
    props
        .adopt(
            props
                .propose(
                    PropertyFamily::String,
                    1,
                    Some(PropertyValue::String("Mira".into())),
                )
                .unwrap(),
        )
        .unwrap();
    k.register_native_npc_with_properties(
        source,
        Arc::new(
            NativeProgram::prepare(
                vec![branch(24, "heard"), branch(38, "direct")],
                Default::default(),
            )
            .unwrap(),
        ),
        3.,
        props,
    )
    .unwrap();
    let say = |text: &str| SocialRequest::Talk(text.into());
    k.apply_social(actor, say("other")).unwrap();
    assert!(k.step_native_npcs().is_empty());
    assert!(k.fellowships.quests[&1].get("heard").is_none());
    k.apply_social(actor, say("HELLO")).unwrap();
    for _ in 0..3 {
        assert!(k.step_native_npcs().is_empty());
    }
    assert!(k.fellowships.quests[&1].get("heard").is_some());
    assert!(k.fellowships.quests[&1].get("direct").is_none());
    k.apply_social(
        actor,
        SocialRequest::TalkDirect {
            text: "Hello".into(),
            target: source,
        },
    )
    .unwrap();
    for _ in 0..3 {
        assert!(k.step_native_npcs().is_empty());
    }
    assert_eq!(
        k.fellowships.quests[&1].get("direct").unwrap().completions,
        1
    );
    assert!(k.social.events.iter().any(|event|matches!(event,SocialEvent::System{recipient,chat_type:4,text} if *recipient==actor && text=="You tell Mira, \"Hello\"")));
}

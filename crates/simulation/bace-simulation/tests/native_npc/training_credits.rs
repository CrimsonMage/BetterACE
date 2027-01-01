use super::*;
#[test]
fn nullable_credit_changes_match_compiled_ace_and_reject_underflow() {
    let fixture = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../gameplay/bace-emotes/tests/fixtures/training_credits.csv"
    ));
    let optional = |s: &str| {
        if s == "null" {
            None
        } else {
            Some(s.parse::<i32>().unwrap())
        }
    };
    let mut count = 0;
    for row in fixture
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let f: Vec<_> = row.split(',').collect();
        let total = optional(f[0]);
        let available = optional(f[1]);
        let amount = f[2].parse().unwrap();
        let ranks = RankTable::new(&[0, 10]).unwrap();
        let mut character = CharacterProgression::new(
            &[],
            Arc::new(ProgressionTables {
                attributes: ranks.clone(),
                vitals: ranks.clone(),
                trained_skills: ranks.clone(),
                specialized_skills: ranks,
            }),
            0,
            0,
        )
        .unwrap();
        if let Some(credits) = available {
            character = character
                .with_training(
                    Arc::new(bace_character::SkillTrainingRules::new(&[]).unwrap()),
                    credits as u32,
                    &[],
                )
                .unwrap();
        }
        let mut state = bace_character::CharacterServiceState {
            level: 1,
            total_experience: 0,
            titles: vec![],
            enlightenment: 0,
            sanctuary: None,
            total_skill_credits: total,
        };
        let change = character.propose_training_credits(&state, amount).unwrap();
        assert_eq!(change.after_total, optional(f[3]));
        assert_eq!(change.after_available, optional(f[4]).map(|n| n as u32));
        let before = character.available_skill_credits();
        let mut wrong = change.clone();
        wrong.after_revision += 1;
        assert!(
            character
                .adopt_training_credits(&mut state, &wrong)
                .is_err()
        );
        assert_eq!(character.available_skill_credits(), before);
        character
            .adopt_training_credits(&mut state, &change)
            .unwrap();
        assert_eq!(character.available_skill_credits(), change.after_available);
        assert_eq!(state.total_skill_credits, change.after_total);
        if character.available_skill_credits() == Some(0) {
            assert!(character.propose_training_credits(&state, -1).is_err());
        }
        count += 1;
    }
    assert_eq!(count, 6);
}
#[test]
fn npc_credit_debit_uses_canonical_owner_and_joint_receipt() {
    let mut k = xp_kernel_with_credit(1.0, 1.0, Some(10), 0);
    install(
        &mut k,
        vec![set(
            7,
            None,
            vec![EmoteAction {
                r#type: 47,
                amount: Some(-3),
                ..Default::default()
            }],
        )],
    );
    k.step().unwrap();
    let proposal = k.take_npc_proposal().unwrap();
    let ticket = k.prepare_npc_training_credits(&proposal).unwrap();
    assert_eq!(ticket.change.after_available, Some(2));
    assert_eq!(ticket.change.after_total, Some(7));
    assert_eq!(
        k.character(EntityId(1)).unwrap().available_skill_credits(),
        Some(5)
    );
    assert!(
        k.complete_npc_service(
            &proposal,
            bace_gameplay_api::NpcCompletion::Applied { post_delay: 0.0 }
        )
        .is_err()
    );
    let mut wrong = ticket.clone();
    wrong.change.after_total = Some(99);
    assert!(k.confirm_npc_training_credits_committed(&wrong).is_err());
    k.confirm_npc_training_credits_committed(&ticket).unwrap();
    assert_eq!(
        k.character(EntityId(1)).unwrap().available_skill_credits(),
        Some(2)
    );
    assert_eq!(
        k.npc_character_services(EntityId(1))
            .unwrap()
            .total_skill_credits,
        Some(7)
    );
    assert!(k.confirm_npc_training_credits_committed(&ticket).is_err());
}

fn skill_kernel(pp: u32) -> Kernel {
    use bace_gameplay_api::{ProgressionTarget, SkillAdvancement, TraitDetails};
    let mut k = kernel_with_pools(16, false, 0., 2., [3, 4, 5]);
    k.take_character(binding()).unwrap();
    let ranks = RankTable::new(&[0, 10, 50, 100]).unwrap();
    let character = CharacterProgression::with_state(
        &[bace_character::TraitState {
            progress: bace_character::TraitProgress {
                target: ProgressionTarget::Skill(6),
                advancement: SkillAdvancement::Trained,
                experience_spent: pp,
            },
            details: TraitDetails::Skill {
                initial_level: 0,
                resistance_at_last_check: 27,
                last_used_time: 14.5,
            },
        }],
        Arc::new(ProgressionTables {
            attributes: ranks.clone(),
            vitals: ranks.clone(),
            trained_skills: ranks.clone(),
            specialized_skills: ranks,
        }),
        100,
        4,
    )
    .unwrap()
    .with_training(
        Arc::new(
            bace_character::SkillTrainingRules::new(&[bace_character::SkillCosts {
                skill: 6,
                trained_cost: 4,
                specialized_cost: 6,
            }])
            .unwrap(),
        ),
        20,
        &[],
    )
    .unwrap();
    k.register_character(binding(), character).unwrap();
    k.register_character_skill_inputs(
        EntityId(1),
        bace_simulation::PreparedCharacterSkillInputs {
            attack_skill: 6,
            inputs: vec![(
                6,
                bace_character::SkillValueInputs {
                    formula: bace_character::VitalFormula {
                        enabled: true,
                        divisor: 1,
                        attribute1: 1,
                        attribute2: 0,
                    },
                    usable_untrained: false,
                    base_attributes: [100; 6],
                    current_attributes: [100; 6],
                    bonuses: Default::default(),
                    multiplier: 1.,
                    vitae: 1.,
                    additive: 0,
                },
            )],
            shield: None,
            attribute_modifiers: [Default::default(); 6],
        },
    )
    .unwrap();
    k
}
#[test]
fn npc_full_skill_reset_uses_existing_character_proposal_and_exact_receipt() {
    use bace_gameplay_api::{ProgressionTarget, SkillAdvancement};
    let mut k = skill_kernel(50);
    install(
        &mut k,
        vec![set(
            7,
            None,
            vec![EmoteAction {
                r#type: 110,
                stat: Some(6),
                ..Default::default()
            }],
        )],
    );
    k.step().unwrap();
    let proposal = k.take_npc_proposal().unwrap();
    let ticket = k.prepare_npc_skill_reset(&proposal).unwrap();
    assert_eq!(
        k.character(EntityId(1))
            .unwrap()
            .projection(ProgressionTarget::Skill(6))
            .unwrap()
            .advancement,
        SkillAdvancement::Trained
    );
    // Existing compiled-original Player_Skills fixture: lower,6,2,0,1 ... 150,24.
    assert_eq!(ticket.change.after.advancement, SkillAdvancement::Untrained);
    assert_eq!(ticket.change.available_experience, 150);
    assert_eq!(ticket.change.available_skill_credits, 24);
    let mut wrong = ticket.clone();
    wrong.change.available_skill_credits += 1;
    assert!(k.confirm_npc_skill_reset_committed(&wrong).is_err());
    k.reject_npc_skill_reset(&ticket).unwrap();
    assert_eq!(
        k.character(EntityId(1)).unwrap().available_experience(),
        100
    );
    let retry = k.prepare_npc_skill_reset(&proposal).unwrap();
    assert_eq!(retry, ticket);
    k.confirm_npc_skill_reset_committed(&retry).unwrap();
    assert_eq!(
        k.character(EntityId(1)).unwrap().available_experience(),
        150
    );
    assert_eq!(
        k.character(EntityId(1)).unwrap().available_skill_credits(),
        Some(24)
    );
    assert!(k.confirm_npc_skill_reset_committed(&retry).is_err());
}

fn award_kernel(pp: u32, total: u64, action: EmoteAction) -> Kernel {
    let mut k = skill_kernel(pp);
    k.register_npc_character_services(
        EntityId(1),
        bace_character::CharacterServiceState {
            level: if total >= 300 {
                3
            } else if total >= 100 {
                2
            } else {
                1
            },
            total_experience: total,
            total_skill_credits: Some(28),
            titles: vec![],
            enlightenment: 0,
            sanctuary: None,
        },
        bace_quests::ContractRegistry::restore(vec![]).unwrap(),
    )
    .unwrap();
    // XP type Emote is a direct grant. Neither quest nor kill rates apply.
    k.register_npc_experience_table(
        Arc::new(
            bace_character::CharacterLevelTable::prepare(vec![0, 0, 100, 300], vec![0, 0, 3, 0])
                .unwrap(),
        ),
        2.,
        4.,
    )
    .unwrap();
    install(&mut k, vec![set(7, None, vec![action])]);
    k.step().unwrap();
    k
}
#[test]
fn npc_skill_emotes_credit_only_the_target_and_adopt_one_exact_revision() {
    use bace_gameplay_api::ProgressionTarget;
    // ACE Player_Skills.cs uses next *remaining* rank XP for points and
    // whole-rank width for proportional awards. These amounts cross level 2.
    for (kind, amount, percent, min, max, expected) in [
        (28, 30, 0., 0, 0, 30),
        (29, 1, 0., 0, 0, 35),
        (29, 2, 0., 0, 0, 70),
        (50, 0, 0.5, 0, 0, 20),
        (50, 0, 0.3125, 0, 0, 12),
        (50, 0, 0.75, 0, 15, 15),
        (50, 0, 0.1, 17, 0, 17),
    ] {
        let mut k = award_kernel(
            15,
            90,
            EmoteAction {
                r#type: kind,
                stat: Some(6),
                amount: Some(amount),
                percent: Some(percent),
                min: Some(min),
                max: Some(max),
                ..Default::default()
            },
        );
        let p = k.take_npc_proposal().unwrap();
        let ticket = k.prepare_npc_skill_reset(&p).unwrap();
        assert_eq!(
            ticket
                .vitals
                .iter()
                .map(|v| (v.before, v.after))
                .collect::<Vec<_>>(),
            [(3, 10), (4, 10), (5, 10)]
        );
        assert!(k.world().has_reserved_vitals(EntityId(1)));
        assert_eq!(
            ticket.rank_effect.map(|r| r.base),
            (expected >= 35).then_some(102)
        );
        let earned = ticket.earned.as_ref().unwrap();
        assert_eq!(earned.credited, u64::from(expected));
        let actor = EntityId(1);
        assert_eq!(
            k.npc_character_services(actor).unwrap().total_experience,
            90
        );
        assert_eq!(k.character(actor).unwrap().available_experience(), 100);
        let mut wrong = ticket.clone();
        wrong.earned.as_mut().unwrap().credited += 1;
        assert!(k.confirm_npc_skill_reset_committed(&wrong).is_err());
        wrong = ticket.clone();
        wrong.vitals[1].after -= 1;
        assert!(k.confirm_npc_skill_reset_committed(&wrong).is_err());
        assert!(k.reject_npc_skill_reset(&wrong).is_err());
        k.reject_npc_skill_reset(&ticket).unwrap();
        assert!(!k.world().has_reserved_vitals(actor));
        assert_eq!(k.world().combatant(actor).unwrap().health(), 3);
        let retry = k.prepare_npc_skill_reset(&p).unwrap();
        assert_eq!(retry, ticket);
        k.confirm_npc_skill_reset_committed(&ticket).unwrap();
        assert!(k.confirm_npc_skill_reset_committed(&ticket).is_err());
        assert!(!k.world().has_reserved_vitals(actor));
        for vital in &ticket.vitals {
            assert_eq!(k.world().vital(actor, vital.vital).unwrap().current, 10);
        }
        let state = k.npc_character_services(actor).unwrap();
        assert_eq!(state.total_experience, 90 + u64::from(expected));
        assert_eq!(state.total_skill_credits, Some(31));
        assert_eq!(state.level, 2);
        let c = k.character(actor).unwrap();
        assert_eq!(c.available_skill_credits(), Some(23));
        assert_eq!(c.available_experience(), 100);
        assert_eq!(
            c.projection(ProgressionTarget::Skill(6))
                .unwrap()
                .experience_spent,
            15 + expected
        );
        assert_eq!(c.revision(), 5);
    }
}
#[test]
fn npc_skill_caps_never_consume_preexisting_character_xp() {
    for (pp, total, grant) in [(90, 150, 10), (100, 150, 0), (50, 297, 3), (50, 300, 0)] {
        let mut k = award_kernel(
            pp,
            total,
            EmoteAction {
                r#type: 28,
                stat: Some(6),
                amount: Some(50),
                ..Default::default()
            },
        );
        let p = k.take_npc_proposal().unwrap();
        let ticket = k.prepare_npc_skill_reset(&p).unwrap();
        assert_eq!(ticket.earned.as_ref().unwrap().credited, u64::from(grant));
        assert_eq!(ticket.change.after.experience_spent, pp + grant);
        assert_eq!(
            ticket.rank_effect.is_some_and(|r| r.reached_maximum),
            pp == 90
        );
        assert_eq!(!ticket.vitals.is_empty(), total == 297);
        k.confirm_npc_skill_reset_committed(&ticket).unwrap();
        assert_eq!(
            k.character(EntityId(1)).unwrap().available_experience(),
            100
        );
    }
}

#[test]
fn npc_skill_vitae_matches_death_level_threshold_and_never_advances_on_rejection() {
    let actor = EntityId(1);
    // Pinned Player_Xp.VitaeCPPoolThreshold at death level 1 and 95% is 17.
    for (amount, pool, value) in [(16, 16, 0.95), (17, 0, 0.96)] {
        let mut k = award_kernel(
            15,
            22,
            EmoteAction {
                r#type: 28,
                stat: Some(6),
                amount: Some(amount),
                ..Default::default()
            },
        );
        k.register_player_death_state(
            actor,
            bace_simulation::PlayerDeathState {
                death_level: 1,
                ..Default::default()
            },
        )
        .unwrap();
        let mut registry = bace_magic::EnchantmentRegistry::new(16).unwrap();
        let init = registry
            .propose_vitae(1, Some(&vitae::template()), Some(0.95), None)
            .unwrap();
        registry.adopt_vitae(init).unwrap();
        k.register_magic_registry(actor, registry, true).unwrap();
        let p = k.take_npc_proposal().unwrap();
        let t = k.prepare_npc_skill_reset(&p).unwrap();
        assert!(t.vitals.is_empty());
        assert!(!k.world().has_reserved_vitals(actor));
        let mut stale = t.clone();
        stale.vitae.as_mut().unwrap().after.vitae_pool += 1;
        assert!(k.confirm_npc_skill_reset_committed(&stale).is_err());
        k.reject_npc_skill_reset(&t).unwrap();
        assert_eq!(k.player_death_state(actor).unwrap().vitae_pool, 0);
        assert_eq!(
            k.magic_registry(actor).unwrap().entries()[0].spec.value,
            0.95
        );
        let retry = k.prepare_npc_skill_reset(&p).unwrap();
        k.confirm_npc_skill_reset_committed(&retry).unwrap();
        assert!(k.confirm_npc_skill_reset_committed(&retry).is_err());
        assert_eq!(k.player_death_state(actor).unwrap().vitae_pool, pool);
        assert_eq!(
            k.magic_registry(actor).unwrap().entries()[0].spec.value,
            value
        );
        assert_eq!(
            k.magic_registry(actor).unwrap().revision(),
            if amount == 16 { 1 } else { 2 }
        );
        assert_eq!(k.world().combatant(actor).unwrap().health(), 3);
    }
}

//! Live-owner cases use a deterministic large skill gap and ACE's exact
//! five second failure cooldown (150 simulation ticks).
use super::*;
use bace_character::{
    CharacterProgression, ProgressionTables, RankTable, SkillValueInputs, SkillValues, VitalFormula,
};
use bace_entity::{Combatant, CombatantProfile, VitalPool};
use bace_gameplay_api::{SessionId, SkillAdvancement, staff::StaffRegistration};
use bace_types::AccountId;
use std::sync::Arc;

fn binding(id: u32) -> CharacterBinding {
    CharacterBinding {
        actor: EntityId(id),
        account: AccountId(id.into()),
        session: SessionId(id.into()),
    }
}
fn context(sequence: u32) -> ActionContext {
    ActionContext {
        actor: binding(1).actor,
        account: binding(1).account,
        session: binding(1).session,
        sequence,
    }
}
fn kernel(deceive: bool) -> Kernel {
    kernel_with_options(deceive, 0)
}

fn kernel_with_options(deceive: bool, display: u32) -> Kernel {
    let mut k = crate::synthetic_scenario(2, 1).unwrap();
    k.configure_social_random(Arc::new(bace_random::RandomRoot::new([8; 32], 1).unwrap()))
        .unwrap();
    for id in 1..=3 {
        let b = binding(id);
        let actor = b.actor;
        k.world
            .register_combatant(
                actor,
                Combatant::new(CombatantProfile {
                    maximum_health: 100,
                    melee_damage: 5,
                    melee_range: 2.,
                    attack_duration: 1.,
                    strike_offsets: vec![0.3],
                    player: id != 3,
                })
                .unwrap()
                .with_resources(
                    Some(VitalPool {
                        current: 7,
                        maximum: 9,
                    }),
                    Some(VitalPool {
                        current: 10,
                        maximum: 13,
                    }),
                )
                .unwrap(),
            )
            .unwrap();
        let stats = [10, 20, 30, 40, 50, 60];
        let input = SkillValueInputs {
            formula: VitalFormula {
                enabled: true,
                attribute1: 1,
                attribute2: 0,
                divisor: 1,
            },
            usable_untrained: false,
            base_attributes: stats,
            current_attributes: stats,
            bonuses: Default::default(),
            multiplier: 1.,
            vitae: 1.,
            additive: 0,
        };
        let skills = [(19, 1), (20, 3000), (27, 6000)];
        k.combat
            .set_skills(
                actor,
                crate::PreparedCharacterSkillInputs {
                    attack_skill: 19,
                    inputs: skills.map(|(id, _)| (id, input)).to_vec(),
                    shield: None,
                    attribute_modifiers: [crate::PreparedAttributeModifier::default(); 6],
                },
                &skills.map(|(skill, current)| SkillValues {
                    skill,
                    advancement: SkillAdvancement::Trained,
                    base: 5,
                    current,
                }),
                0,
            )
            .unwrap();
        if id == 3 {
            continue;
        }
        let ranks = RankTable::new(&[0, 10]).unwrap();
        use bace_character::{TraitProgress, TraitState};
        use bace_gameplay_api::{AttributeId, ProgressionTarget, TraitDetails, VitalId};
        let state = |target, details| TraitState {
            progress: TraitProgress {
                target,
                experience_spent: 0,
                advancement: SkillAdvancement::Inactive,
            },
            details,
        };
        let mut traits = (1..=6)
            .map(|id| {
                state(
                    ProgressionTarget::Attribute(AttributeId::try_from(id).unwrap()),
                    TraitDetails::Attribute {
                        starting_value: id * 10,
                    },
                )
            })
            .collect::<Vec<_>>();
        traits.extend([1, 3, 5].map(|id| {
            state(
                ProgressionTarget::Vital(VitalId::try_from(id).unwrap()),
                TraitDetails::Vital {
                    starting_value: 100,
                    current: 7,
                },
            )
        }));
        k.register_character(
            b,
            CharacterProgression::with_state(
                &traits,
                Arc::new(ProgressionTables {
                    attributes: ranks.clone(),
                    vitals: ranks.clone(),
                    trained_skills: ranks.clone(),
                    specialized_skills: ranks,
                }),
                0,
                0,
            )
            .unwrap(),
        )
        .unwrap();
        k.register_character_ui(
            b,
            crate::OwnedUiState {
                state: bace_gameplay_api::CharacterUi {
                    options1: if deceive { 0x200 } else { 0 },
                    options2: if id == 2 { display } else { !display },
                    ..Default::default()
                },
                known_spells: vec![],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
        k.register_staff(StaffRegistration {
            binding: b,
            privileges: Default::default(),
        })
        .unwrap();
    }
    k
}
fn assess(k: &mut Kernel, sequence: u32) -> CreatureAssessment {
    k.assess_creature(
        context(sequence),
        EntityId(2),
        Some(binding(2)),
        u64::from(sequence),
    )
    .unwrap()
    .unwrap()
}
#[test]
fn attempted_deception_uses_person_skill_then_cached_failure_until_tick_150() {
    let mut k = kernel(true);
    k.world.damage_unattributed(EntityId(2), 23).unwrap();
    let failed = assess(&mut k, 1);
    assert!(!failed.success);
    assert_eq!(
        (failed.health, failed.maximum_health, failed.attributes),
        (77, 100, None)
    );
    assert!(
        k.roll_assessment(EntityId(1), EntityId(3), false, 20)
            .unwrap()
    );
    k.combat
        .skills
        .get_mut(&EntityId(1))
        .unwrap()
        .values
        .get_mut(&19)
        .unwrap()
        .current = 6000;
    k.tick = 149;
    assert_eq!(assess(&mut k, 2), failed);
    k.tick = 150;
    let success = assess(&mut k, 3);
    assert!(success.success);
    assert_eq!(
        success.attributes,
        Some([10, 20, 30, 40, 50, 60, 7, 10, 9, 13])
    );
    k.combat
        .skills
        .get_mut(&EntityId(1))
        .unwrap()
        .values
        .get_mut(&19)
        .unwrap()
        .current = 1;
    k.tick = 1000;
    assert!(assess(&mut k, 4).success);
    k.assess_creature(context(5), EntityId(0), None, 5).unwrap();
    assert!(!assess(&mut k, 6).success);
}
#[test]
fn wrong_peer_or_examiner_cannot_authorize_and_disabling_deception_allows_assessment() {
    let mut k = kernel(false);
    let mut wrong = context(51);
    wrong.session = SessionId(555);
    assert!(
        k.assess_creature(wrong, EntityId(2), Some(binding(2)), 11)
            .is_err()
    );
    assert!(
        k.assess_creature(context(1), EntityId(2), Some(binding(1)), 12)
            .is_err()
    );
    assert_eq!(k.staff.selections[&EntityId(1)].requested_appraisal, None);
    assert!(assess(&mut k, 2).success);
    assert!(
        k.assess_creature(context(2), EntityId(0), None, 13)
            .is_err()
    );
    assert_eq!(
        k.staff.selections[&EntityId(1)].current_appraisal,
        Some(EntityId(2))
    );
}
#[test]
fn recycled_body_cannot_inherit_a_successful_roll() {
    let mut k = kernel(true);
    let mut selection = k.staff.selections[&EntityId(1)];
    selection.requested_appraisal = Some(EntityId(2));
    selection.current_appraisal = Some(EntityId(2));
    selection.current_body = Some(bace_types::ObjectGuid(42));
    selection.requested_body = selection.current_body;
    k.staff.selections.insert(EntityId(1), selection);
    assert!(!assess(&mut k, 1).success);
    assert_eq!(k.staff.selections[&EntityId(1)].current_appraisal, None);
}

#[test]
fn failed_assessment_notifies_the_target_unless_appraisal_is_squelched() {
    use bace_gameplay_api::social::SocialIdentity;
    use bace_social::{SocialPreferences, SocialPresence};
    for suppressed in [false, true] {
        let mut k = kernel(true);
        for (id, name) in [(1, "Examiner"), (2, "Target")] {
            k.register_social_presence(
                SocialPresence {
                    identity: SocialIdentity {
                        character: EntityId(id),
                        account: binding(id).account,
                        name: name.into(),
                    },
                    access: 1,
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
                    global_mask: if suppressed && id == 2 { 1 << 16 } else { 0 },
                    ..Default::default()
                },
            )
            .unwrap();
        }
        for sequence in 1..=2 {
            let failed = assess(&mut k, sequence);
            assert!(!failed.success);
            assert_eq!(failed.notify_failure, !suppressed);
        }
    }
}

#[test]
fn ace_vital_highlights_compare_enchanted_maxima_after_vitae_and_rounding() {
    use bace_magic::EnchantmentRegistry;
    let actor = EntityId(2);
    for (deceive, enchanted) in [(false, false), (false, true), (true, true)] {
        let mut k = kernel(deceive);
        k.characters
            .register_native_services(
                actor,
                bace_character::CharacterServiceState {
                    titles: vec![],
                    level: 28,
                    total_experience: 0,
                    enlightenment: 2,
                    sanctuary: None,
                    total_skill_credits: None,
                },
                bace_quests::ContractRegistry::restore(vec![]).unwrap(),
            )
            .unwrap();
        k.vital_inputs.insert(
            actor,
            crate::PreparedVitalInputs {
                formulas: [(2, 2), (2, 1), (6, 1)].map(|(attribute1, divisor)| VitalFormula {
                    enabled: true,
                    attribute1,
                    attribute2: 0,
                    divisor,
                }),
                equipped_health: vec![],
            },
        );
        let enchant = |spell, stat_type, stat_key, value| {
            vital_effect(actor, spell, stat_type, stat_key, value)
        };
        let mut effects = vec![enchant(666, 0, 0, 0.5)];
        if enchanted {
            effects.extend([
                enchant(101, 0x9001, 2, 10.),
                enchant(102, 0x9002, 3, -10.),
                enchant(103, 0x9002, 5, 4.),
            ]);
        }
        k.register_magic_registry(
            actor,
            EnchantmentRegistry::restore(8, 1, effects).unwrap(),
            true,
        )
        .unwrap();
        // ACE CreatureVital.GetMaxValue(false) includes +4 Enlightenment and
        // 50% Vitae. Endurance raises Health to Round(119/2), Stamina loses
        // ten after scaling, and Mana gains four. Current pools are depleted.
        assert_eq!(
            k.project_unenchanted_maxima(actor).unwrap(),
            Some([57, 60, 80])
        );
        let maxima = k.project_live_maxima(actor).unwrap().unwrap();
        assert_eq!(
            maxima,
            if enchanted {
                [60, 55, 84]
            } else {
                [57, 60, 80]
            }
        );
        k.world.replace_vital_maxima(actor, maxima).unwrap();
        k.world.damage_unattributed(actor, 5).unwrap();
        let view = assess(&mut k, 1);
        assert_eq!(view.level, Some(28));
        assert_eq!(view.success, !deceive);
        assert_eq!(
            view.attribute_mask,
            (enchanted && !deceive).then_some((0x1c2, 0x142))
        );
    }
}

#[test]
fn player_display_options_use_the_subject_even_on_failed_assessment() {
    for display in [0, 2, 4, 8, 16, 32, 0x3e] {
        let mut k = kernel_with_options(true, display);
        let actor = EntityId(2);
        k.register_player_death_state(
            actor,
            crate::PlayerDeathState {
                num_deaths: 9,
                ..Default::default()
            },
        )
        .unwrap();
        k.social.chat_eligibility.insert(
            actor,
            (
                bace_social::ChatEligibility {
                    player_age_seconds: 91,
                    ..Default::default()
                },
                0,
            ),
        );
        let view = assess(&mut k, 1);
        assert!(!view.success);
        assert_eq!(view.age, (display & 32 != 0).then_some(91));
        assert_eq!(view.deaths, (display & 16 != 0).then_some(9));
        assert_eq!(view.display_saved, (display & 14) as u8);
    }
}

#[test]
fn ace_attribute_minimum_does_not_color_unmodified_zero_npc_stats() {
    assert_eq!(
        modifier_mask([0; 6], [1; 6], None, [Some(10), None, None]),
        None
    );
    assert_eq!(
        modifier_mask([0; 6], [1, 1, 1, 4, 1, 1], None, [Some(10), None, None]),
        Some((8, 8))
    );
}

fn vital_effect(
    actor: EntityId,
    spell: u32,
    stat_type: u32,
    stat_key: u32,
    value: f32,
) -> bace_magic::EnchantmentEntry {
    use bace_magic::{EnchantmentEntry, EnchantmentSpec, MagicSchool};
    EnchantmentEntry {
        spell,
        caster: actor.0,
        school: MagicSchool::Life,
        spec: EnchantmentSpec {
            category: spell as u16,
            power: 1,
            duration: -1.,
            layer: 1,
            stat_type,
            stat_key,
            value,
            beneficial: value > 0.,
            set_id: None,
        },
        start_time: 0.,
        is_set_spell: false,
        is_level8_aura: false,
        metadata: Default::default(),
    }
}

#[test]
fn ace_npc_vital_highlights_compare_two_maxima_without_player_bonuses() {
    // ACE 47edade3 CreatureVital.GetMaxValue(false/true) with portal
    // 0x0e000003. Depleted current levels and Vitae affect neither color.
    let rows =
        [(1, 80, 10), (3, 10, 0)].map(|(id, init_level, level_from_cp)| bace_content::Property {
            id,
            value: bace_content::SecondaryAttribute {
                init_level,
                level_from_cp,
                current_level: 1,
                ..Default::default()
            },
        });
    let formulas = [(2, 2), (2, 1), (6, 1)].map(|(attribute1, divisor)| VitalFormula {
        enabled: true,
        attribute1,
        attribute2: 0,
        divisor,
    });
    let base = [10, 21, 30, 40, 50, 60];
    let (plain, neutral) = npc_maxima(&rows, formulas, base, base, None).unwrap();
    assert_eq!(plain, [101, 31, 60]);
    assert_eq!(
        modifier_mask(base, base, Some(plain), neutral.map(Some)),
        None
    );

    let current = [10, 31, 30, 40, 50, 60];
    let registry = bace_magic::EnchantmentRegistry::restore(
        8,
        1,
        vec![
            vital_effect(EntityId(2), 666, 0, 0, 0.5),
            vital_effect(EntityId(2), 101, 0x9002, 3, -20.),
            vital_effect(EntityId(2), 102, 0x5002, 5, 1.5),
            vital_effect(EntityId(2), 103, 0x9002, 5, 4.),
        ],
    )
    .unwrap();
    let (plain, active) = npc_maxima(&rows, formulas, base, current, Some(&registry)).unwrap();
    // Health 90 + round(31/2), Stamina 10 + 31 - 20, Mana 60 * 1.5 + 4.
    assert_eq!(plain, [101, 31, 60]);
    assert_eq!(active, [106, 21, 94]);
    assert_eq!(
        modifier_mask(base, current, Some(plain), active.map(Some)),
        Some((0x1c2, 0x142))
    );
    assert_eq!(
        modifier_mask(base, current, Some(plain), [Some(106), None, None]),
        Some((0x42, 0x42))
    );
}

#[test]
fn npc_vital_assessment_rejects_invalid_formula_or_overflow() {
    let mut formula = VitalFormula {
        enabled: true,
        attribute1: 2,
        attribute2: 0,
        divisor: 0,
    };
    assert!(matches!(
        npc_maxima(&[], [formula; 3], [1; 6], [1; 6], None),
        Err(E::CompleteStateRequired)
    ));
    formula.divisor = 1;
    let row = bace_content::Property {
        id: 1,
        value: bace_content::SecondaryAttribute {
            init_level: u32::MAX,
            ..Default::default()
        },
    };
    assert!(matches!(
        npc_maxima(&[row], [formula; 3], [1; 6], [1; 6], None),
        Err(E::CompleteStateRequired)
    ));
}

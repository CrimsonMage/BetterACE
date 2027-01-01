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
        k.register_character(
            b,
            CharacterProgression::new(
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
            .unwrap(),
        )
        .unwrap();
        k.register_character_ui(
            b,
            crate::OwnedUiState {
                state: bace_gameplay_api::CharacterUi {
                    options1: if deceive { 0x200 } else { 0 },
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

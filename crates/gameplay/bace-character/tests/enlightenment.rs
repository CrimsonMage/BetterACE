use bace_character::*;
use bace_gameplay_api::{AttributeId, ProgressionTarget, SkillAdvancement, TraitDetails};
use std::sync::Arc;

#[test]
fn accepted_enlightenment_resets_spending_and_keeps_locked_skills() {
    let table = RankTable::new(&[0, 10, 100]).unwrap();
    let traits = [
        TraitState {
            progress: TraitProgress {
                target: ProgressionTarget::Attribute(AttributeId::Strength),
                experience_spent: 100,
                advancement: SkillAdvancement::Inactive,
            },
            details: TraitDetails::Attribute { starting_value: 60 },
        },
        skill(22),
        skill(44),
    ];
    let mut character = CharacterProgression::with_state(
        &traits,
        Arc::new(ProgressionTables {
            attributes: table.clone(),
            vitals: table.clone(),
            trained_skills: table.clone(),
            specialized_skills: table,
        }),
        100,
        7,
    )
    .unwrap()
    .with_training(
        Arc::new(
            SkillTrainingRules::new(&[
                SkillCosts {
                    skill: 22,
                    trained_cost: 0,
                    specialized_cost: 4,
                },
                SkillCosts {
                    skill: 44,
                    trained_cost: 4,
                    specialized_cost: 4,
                },
            ])
            .unwrap(),
        ),
        1,
        &[],
    )
    .unwrap()
    .with_luminance(LuminanceState {
        available: 10,
        maximum: 100,
    })
    .unwrap();
    let services = CharacterServiceState {
        level: 275,
        total_experience: 1_000_000,
        titles: vec![1],
        enlightenment: 0,
        sanctuary: None,
        total_skill_credits: Some(55),
    };
    let properties = |id| {
        if id == 287 {
            1001
        } else if id == ENLIGHTENMENT_AURAS[0] {
            5
        } else if ENLIGHTENMENT_AURAS.contains(&id) {
            6
        } else {
            0
        }
    };
    assert_eq!(
        check_enlightenment(&services, properties, 24),
        Err(EnlightenmentError::Space)
    );
    assert!(check_enlightenment(&services, properties, 25).is_ok());
    let mut later_title = services.clone();
    later_title.titles.push(894);
    let staged = character.prepare_enlightenment(&later_title, 53).unwrap();
    assert_eq!(staged.title, Some(889));
    assert_eq!(staged.services.titles, [1, 889, 894]);
    let mut known = later_title;
    known.titles = vec![1, 889, 894];
    let repeated = character.prepare_enlightenment(&known, 53).unwrap();
    assert_eq!(repeated.title, None);
    assert_eq!(repeated.services.titles, known.titles);
    let staged = character.prepare_enlightenment(&services, 53).unwrap();
    assert_eq!(character.available_experience(), 100);
    let committed = character
        .adopt_enlightenment(staged)
        .map_err(|_| "stale")
        .unwrap();
    assert_eq!(
        (
            committed.level,
            committed.enlightenment,
            committed.total_experience
        ),
        (1, 1, 0)
    );
    assert_eq!(committed.titles, [1, ENLIGHTENMENT_TITLES[0]]);
    assert_eq!(character.available_experience(), 0);
    assert_eq!(character.available_skill_credits(), Some(53));
    assert_eq!(character.luminance(), None);
    assert_eq!(character.revision(), 8);
    assert_eq!(
        character
            .projection(ProgressionTarget::Skill(22))
            .unwrap()
            .advancement,
        SkillAdvancement::Trained
    );
    assert_eq!(
        character
            .projection(ProgressionTarget::Skill(44))
            .unwrap()
            .advancement,
        SkillAdvancement::Untrained
    );
    assert!(character.traits().all(|entry| entry.experience_spent == 0));
}

fn skill(id: u32) -> TraitState {
    TraitState {
        progress: TraitProgress {
            target: ProgressionTarget::Skill(id),
            experience_spent: 10,
            advancement: SkillAdvancement::Specialized,
        },
        details: TraitDetails::Skill {
            initial_level: 10,
            resistance_at_last_check: 0,
            last_used_time: 0.0,
        },
    }
}

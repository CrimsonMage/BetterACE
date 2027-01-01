use super::*;

#[test]
fn native_title_and_contract_queries_read_receipt_adopted_character_owners() {
    let mut k = kernel(8);
    k.register_character_ui(
        binding(),
        bace_simulation::OwnedUiState {
            state: Default::default(),
            known_spells: vec![],
            component_templates: vec![],
            entered: true,
        },
    )
    .unwrap();
    k.register_npc_character_services(
        EntityId(1),
        bace_character::CharacterServiceState {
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
    k.register_npc_contract_definitions(vec![7]).unwrap();
    install(
        &mut k,
        vec![
            set(
                7,
                None,
                vec![
                    EmoteAction {
                        r#type: 34,
                        amount: Some(33),
                        ..Default::default()
                    },
                    EmoteAction {
                        r#type: 119,
                        stat: Some(7),
                        ..Default::default()
                    },
                    EmoteAction {
                        r#type: 71,
                        min: Some(1),
                        max: Some(1),
                        message: Some("titles".into()),
                        ..Default::default()
                    },
                    EmoteAction {
                        r#type: 36,
                        stat: Some(261),
                        min: Some(33),
                        max: Some(33),
                        message: Some("selected".into()),
                        ..Default::default()
                    },
                    EmoteAction {
                        r#type: 36,
                        stat: Some(262),
                        min: Some(1),
                        max: Some(1),
                        message: Some("count".into()),
                        ..Default::default()
                    },
                ],
            ),
            set(
                35,
                Some("titles"),
                vec![EmoteAction {
                    r#type: 8,
                    message: Some("title present".into()),
                    ..Default::default()
                }],
            ),
            set(
                22,
                Some("selected"),
                vec![EmoteAction {
                    r#type: 8,
                    message: Some("display accepted".into()),
                    ..Default::default()
                }],
            ),
            set(
                22,
                Some("count"),
                vec![EmoteAction {
                    r#type: 8,
                    message: Some("count accepted".into()),
                    ..Default::default()
                }],
            ),
        ],
    );
    k.step().unwrap();
    let title = k.take_npc_proposal().unwrap();
    assert!(matches!(title.effect, NpcEffect::CharacterService { .. }));
    assert!(
        k.npc_character_services(EntityId(1))
            .unwrap()
            .titles
            .is_empty()
    );
    k.confirm_npc_committed(&title).unwrap();
    assert_eq!(k.npc_character_services(EntityId(1)).unwrap().titles, [33]);
    assert_eq!(k.character_ui(EntityId(1)).unwrap().display_title, 0);
    let context = bace_gameplay_api::ActionContext {
        actor: binding().actor,
        account: binding().account,
        session: binding().session,
        sequence: 1,
    };
    k.apply_ui(context, bace_gameplay_api::UiRequest::TitleSet(33))
        .unwrap();
    k.step().unwrap();
    let contract = k.take_npc_proposal().unwrap();
    assert!(matches!(contract.effect, NpcEffect::Contract { .. }));
    assert!(k.npc_contracts(EntityId(1)).unwrap().entries().is_empty());
    k.confirm_npc_committed(&contract).unwrap();
    assert_eq!(k.npc_contracts(EntityId(1)).unwrap().entries()[0].id, 7);
    for _ in 0..12 {
        k.step().unwrap();
    }
    assert!(
        matches!(k.take_npc_notification().unwrap().operation,bace_gameplay_api::NpcOperation::Text{text,..}if text=="title present")
    );
    for expected in ["display accepted", "count accepted"] {
        assert!(
            matches!(k.take_npc_notification().unwrap().operation,bace_gameplay_api::NpcOperation::Text{text,..}if text == expected)
        );
    }
}

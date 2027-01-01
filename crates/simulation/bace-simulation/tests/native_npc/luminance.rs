use super::*;

#[test]
fn set_maximum_grant_query_spend_and_cap_use_one_luminance_balance() {
    let mut k = xp_kernel();
    k.configure_social_experience(Arc::new(
        bace_character::CharacterLevelTable::prepare(vec![0, 0, 100], vec![0; 3]).unwrap(),
    ))
    .unwrap();
    let action = |kind, stat, amount| EmoteAction {
        r#type: kind,
        stat,
        amount64: amount,
        ..Default::default()
    };
    install(
        &mut k,
        vec![
            set(
                7,
                None,
                vec![
                    action(115, Some(7), None),  // clear the initial fixture entitlement
                    action(113, None, Some(50)), // no entitlement
                    action(115, Some(7), Some(900)),
                    action(113, None, Some(600)),
                    EmoteAction {
                        r#type: 114,
                        stat: Some(6),
                        min64: Some(600),
                        max64: Some(600),
                        message: Some("balance".into()),
                        ..Default::default()
                    },
                    action(112, None, Some(800)), // insufficient balance
                    action(112, None, Some(400)),
                    action(113, None, Some(1100)),
                    action(113, None, Some(10)), // already full
                ],
            ),
            set(
                22,
                Some("balance"),
                vec![EmoteAction {
                    r#type: 8,
                    message: Some("verified".into()),
                    ..Default::default()
                }],
            ),
        ],
    );
    let mut balances = vec![];
    let mut verified = false;
    for _ in 0..24 {
        let errors = k.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        while let Some(p) = k.take_npc_proposal() {
            let before = k.character(EntityId(1)).unwrap().revision();
            let mut wrong = p.clone();
            wrong.ticket += 1;
            assert!(k.confirm_npc_committed(&wrong).is_err());
            assert_eq!(k.character(EntityId(1)).unwrap().revision(), before);
            k.confirm_npc_committed(&p).unwrap();
            let c = k.character(EntityId(1)).unwrap();
            assert_eq!(c.revision(), before + 1);
            balances.push(c.luminance().map(|v| (v.available, v.maximum)));
        }
        while let Some(n) = k.take_npc_notification() {
            verified |= matches!(n.operation,bace_gameplay_api::NpcOperation::Text { text, .. } if text=="verified");
        }
    }
    assert!(verified);
    assert_eq!(
        balances,
        vec![
            None,
            Some((0, 900)),
            Some((600, 900)),
            Some((200, 900)),
            Some((900, 900))
        ]
    );
}

#[test]
fn oracle_aura_increments_refresh_item_mana_only_after_matching_receipt() {
    let mut k = xp_kernel();
    k.register_equipment_mana(
        binding(),
        bace_simulation::EquipmentManaRecovery {
            fresh: false,
            heartbeat: 5.,
            heartbeat_remaining: 5.,
            rating: 0,
            items: vec![],
        },
    )
    .unwrap();
    // Pinned ACE EmoteType.IncrementIntStat, PropertyInt.LumAugItemManaUsage.
    let increment = EmoteAction {
        r#type: 54,
        stat: Some(339),
        amount: Some(1),
        ..Default::default()
    };
    install(
        &mut k,
        vec![set(7, None, vec![increment.clone(), increment])],
    );
    let mut rank = 0;
    for _ in 0..12 {
        assert!(k.step().unwrap().is_empty());
        while let Some(p) = k.take_npc_proposal() {
            let mut wrong = p.clone();
            wrong.ticket += 1;
            assert!(k.confirm_npc_committed(&wrong).is_err());
            assert_eq!(
                k.equipment_mana_snapshot(EntityId(1)).unwrap().rating,
                5 * rank
            );
            k.confirm_npc_committed(&p).unwrap();
            rank += 1;
            assert_eq!(
                k.equipment_mana_snapshot(EntityId(1)).unwrap().rating,
                5 * rank
            );
        }
    }
    assert_eq!(rank, 2);
}

//! Pinned ACE Healer.DoHealing calls Proficiency.OnSuccessUse only after a
//! successful contest. Skill use, charge and vital changes share one receipt.
use super::*;
use bace_types::AccountId;

fn progressing_healer(total: u64) -> Kernel {
    let mut k = tests::fixture();
    enable_progression(&mut k, total);
    k
}

pub(super) fn enable_progression(k: &mut Kernel, total: u64) {
    k.set_social_epoch(10000).unwrap();
    k.register_social_presence(
        bace_social::SocialPresence {
            identity: bace_gameplay_api::social::SocialIdentity {
                character: EntityId(1),
                account: AccountId(1),
                name: "Healer".into(),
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
            listen_allegiance: true,
            listen_general: true,
            listen_trade: true,
            listen_lfg: true,
            listen_roleplay: true,
            listen_society: true,
        },
        bace_social::SocialPreferences::default(),
    )
    .unwrap();
    k.register_npc_character_services(
        EntityId(1),
        bace_character::CharacterServiceState {
            level: 1,
            total_experience: total,
            titles: vec![],
            enlightenment: 0,
            sanctuary: None,
            total_skill_credits: Some(0),
        },
        bace_quests::ContractRegistry::restore(vec![]).unwrap(),
    )
    .unwrap();
    k.configure_social_experience(Arc::new(
        bace_character::CharacterLevelTable::prepare(vec![0, 0, 10000], vec![0; 3]).unwrap(),
    ))
    .unwrap();
}

#[test]
fn healing_checks_missing_health_once_and_credits_only_the_committed_attempt() {
    let actor = EntityId(1);
    // 60 missing health in peace mode gives difficulty 120. After the full
    // interval this earns 132 XP. The second case hits the level cap.
    for (total, credit, level) in [(0, 132, 1), (9998, 2, 2)] {
        let mut k = progressing_healer(total);
        k.enqueue(tests::use_kit_with_boost(1000)).unwrap();
        let mut proposed = None;
        for _ in 0..30 {
            k.step().unwrap();
            if let Some(outcome) = k.take_healing_kit_outcome()
                && let D::Proposed(ticket) = outcome.result.unwrap()
            {
                proposed = Some(ticket);
                break;
            }
        }
        let ticket = proposed.expect("completed heal");
        let patch = ticket.proficiency.as_ref().expect("successful skill use");
        assert_eq!(patch.change.usage.skill, 21);
        assert_eq!(patch.change.usage.difficulty, 120);
        assert_eq!(patch.change.earned.credited, credit);
        // No spendable XP before the award, even though the check succeeds.
        assert_eq!(patch.change.spent, 0);
        let commit = |revisions| C::Commit {
            correlation: 10,
            operation: ticket.operation,
            receipt: Some(crate::InventoryReceipt {
                operation: ticket.operation,
                revisions,
            }),
        };
        assert!(k.apply_healing_kit_command(commit(vec![])).result.is_err());
        assert_eq!(k.character(actor).unwrap().available_experience(), 0);
        assert_eq!(
            k.npc_character_services(actor).unwrap().total_experience,
            total
        );
        assert_eq!(
            k.world.vital(actor, EntityVital::Health).unwrap().current,
            40
        );
        let receipt = || commit(vec![(EntityId(10), 2)]);
        let result = k.apply_healing_kit_command(receipt()).result;
        assert!(matches!(result, Ok(D::Committed(_))), "{result:?}");
        assert!(k.apply_healing_kit_command(receipt()).result.is_err());
        let character = k.character(actor).unwrap();
        assert_eq!(character.available_experience(), credit);
        assert_eq!(character.revision(), ticket.actor_revision + 1);
        assert_eq!(
            character.projection(patch.change.after.target),
            Some(patch.change.after)
        );
        let services = k.npc_character_services(actor).unwrap();
        assert_eq!(services.total_experience, total + credit);
        assert_eq!(services.level, level);
        assert_eq!(k.inventory.item(EntityId(10)).unwrap().structure, Some(2));
        if level == 2 {
            for vital in [EntityVital::Health, EntityVital::Stamina, EntityVital::Mana] {
                assert_eq!(k.world.vital(actor, vital).unwrap().current, 100);
            }
        }
    }
}

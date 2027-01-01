//! Pinned SentinelCommands.HandleFellowBuff chooses Other spells when the
//! fellowship has multiple members. Unequipped actors isolate that decision.
use super::*;
use bace_gameplay_api::social::{FellowshipRequest, SocialEvent};
use bace_gameplay_api::staff::StaffBuffPlan;
use bace_magic::{EnchantmentMetadata, EnchantmentSpec};

#[test]
fn sentinel_fellowbuff_applies_the_other_plan_once_per_accepted_member() {
    let mut k = teleports::pair();
    for actor in [EntityId(1), EntityId(2)] {
        k.register_magic_caster(
            actor,
            MagicCaster {
                player: true,
                known_spells: BTreeSet::new(),
                school_skills: [1; 5],
                magic_defense: 0,
                mana_conversion: 0,
                components_required: true,
                safe_components: false,
            },
        )
        .unwrap();
        k.register_npc_character_services(
            actor,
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
    }
    k.request_fellowship(
        context(1),
        FellowshipRequest::Create {
            name: "Travelers".into(),
            share_xp: false,
        },
    )
    .unwrap();
    k.request_fellowship(context(2), FellowshipRequest::Recruit(EntityId(2)))
        .unwrap();
    let token = std::iter::from_fn(|| k.take_social_event())
        .find_map(|e| match e {
            SocialEvent::Confirmation {
                recipient: EntityId(2),
                kind: 4,
                token,
                ..
            } => Some(token),
            _ => None,
        })
        .expect("recipient confirmation");
    let visitor = ActionContext {
        actor: EntityId(2),
        session: SessionId(8),
        account: AccountId(2),
        sequence: 1,
    };
    k.request_fellowship(
        visitor,
        FellowshipRequest::Confirm {
            token,
            accepted: true,
        },
    )
    .unwrap();
    k.register_magic_spell(spell(
        100,
        SpellEffect::Enchantment(EnchantmentSpec {
            category: 123,
            power: 100,
            duration: 30.,
            layer: 0,
            stat_type: 1,
            stat_key: 1,
            value: 10.,
            beneficial: true,
            set_id: None,
        }),
    ))
    .unwrap();
    k.register_enchantment_metadata(100, EnchantmentMetadata::default())
        .unwrap();
    k.register_staff_buff_plans(vec![StaffBuffPlan {
        level: 8,
        self_spells: vec![],
        other_spells: vec![100],
        banes: vec![],
        effects: vec![(100, 7)],
        missing: vec![],
    }])
    .unwrap();
    assert_eq!(
        k.staff_buff(
            ActionContext {
                sequence: 2,
                ..visitor
            },
            visitor.actor,
            true,
            8,
            vec![],
            false
        ),
        Err(StaffError::NotAuthorized)
    );
    k.staff_buff(context(3), EntityId(1), true, 8, vec![], false)
        .unwrap();
    let Some(StaffEvent::Scripts { mut targets, .. }) = k.take_staff_event() else {
        panic!("recipient scripts")
    };
    targets.sort_unstable();
    assert_eq!(targets, vec![(EntityId(1), 7), (EntityId(2), 7)]);
    for actor in [EntityId(1), EntityId(2)] {
        let active = k.magic_registry(actor).unwrap().entries();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].spell, 100);
        assert_eq!(active[0].caster, 1);
    }
}

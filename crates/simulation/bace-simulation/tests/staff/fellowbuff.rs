//! Pinned SentinelCommands.HandleFellowBuff chooses Other spells when the
//! fellowship has multiple members. Player_Spells.cs:282–294 sends banes to each wearer.
use super::*;
use bace_gameplay_api::social::{FellowshipRequest, SocialEvent};
use bace_gameplay_api::staff::StaffBuffPlan;
use bace_magic::{EnchantmentMetadata, EnchantmentSpec};

fn fellowship() -> (Kernel, ActionContext) {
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
    for id in [100, 101] {
        k.register_magic_spell(spell(
            id,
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
        k.register_enchantment_metadata(id, EnchantmentMetadata::default())
            .unwrap();
    }
    k.register_staff_buff_plans(vec![StaffBuffPlan {
        level: 8,
        self_spells: vec![],
        other_spells: vec![100],
        banes: vec![101],
        effects: vec![(100, 7)],
        missing: vec![],
    }])
    .unwrap();
    (k, visitor)
}

#[test]
fn sentinel_fellowbuff_applies_the_other_plan_once_per_accepted_member() {
    let (mut k, visitor) = fellowship();
    assert_eq!(
        k.staff_buff(
            ActionContext {
                sequence: 2,
                ..visitor
            },
            visitor.actor,
            true,
            8,
            false
        ),
        Err(StaffError::NotAuthorized)
    );
    k.staff_buff(context(3), EntityId(1), true, 8, false)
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

fn equip(k: &mut Kernel, wearer: u32, stale: bool) {
    use bace_combat::preparation::{
        PhysicalEquipment, PhysicalEquipmentSource, PhysicalPreparation,
        PreparedPhysicalRefreshSource, prepare_physical,
    };
    use bace_content::{BodyPart, Property, WeenieV1};
    use bace_gameplay_api::weapon_combat::{PhysicalAttackHook, PhysicalManeuver};
    use bace_inventory::{InventoryItem, ItemPlace};
    let actor = EntityId(wearer);
    let mut raw = WeenieV1 {
        schema_version: 1,
        weenie_id: wearer,
        class_name: "wearer".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    let mut equipment = Vec::new();
    // ACE WorldObject.IsShield uses CombatUse. Neither jewelry nor the
    // clothing at the ResistMagic boundary should receive a bane.
    for (slot, location, kind, usage, resist) in [
        (1, 4, 2, 0, 9998),
        (2, 0x200000, 6, 4, 0),
        (3, 8, 2, 0, 9999),
        (4, 0x10000, 8, 0, 0),
    ] {
        let entity = wearer * 1000 + slot;
        let mut item = raw.clone();
        item.weenie_id = entity;
        item.weenie_type = kind;
        item.properties.ints = vec![
            Property {
                id: 51,
                value: usage,
            },
            Property {
                id: 36,
                value: resist,
            },
        ];
        k.register_inventory_item(InventoryItem {
            id: EntityId(entity),
            revision: 1,
            template: entity,
            structure: None,
            stack_key: 1,
            place: ItemPlace::Contained {
                container: actor,
                slot,
                equipped: location,
            },
            stack: 1,
            maximum_stack: 1,
            unit_burden: 1,
            unit_value: 1,
            pack_slot: false,
            is_container: false,
            attuned: false,
            trade_reserved: false,
            active_pet: false,
            unique: false,
            quest_allowed: true,
            valid_wield: location,
            incompatible_wield: 0,
            wield_requirements_met: true,
        })
        .unwrap();
        k.register_magic_registry(
            EntityId(entity),
            bace_magic::EnchantmentRegistry::new(16).unwrap(),
            true,
        )
        .unwrap();
        equipment.push(PhysicalEquipmentSource {
            entity,
            revision: if stale && slot == 2 { 2 } else { 1 },
            location,
            weenie: Arc::new(item),
        });
    }
    raw.properties.body_parts = vec![Property {
        id: 0,
        value: BodyPart {
            d_type: 4,
            d_val: 3,
            d_var: 0.2,
            llf: 1.,
            llb: 1.,
            lrf: 1.,
            lrb: 1.,
            mlf: 1.,
            mlb: 1.,
            mrf: 1.,
            mrb: 1.,
            hlf: 1.,
            hlb: 1.,
            hrf: 1.,
            hrb: 1.,
            ..Default::default()
        },
    }];
    let rows = equipment
        .iter()
        .map(|e| PhysicalEquipment {
            entity: e.entity,
            revision: e.revision,
            location: e.location,
            weenie: &e.weenie,
        })
        .collect::<Vec<_>>();
    let profile = Arc::new(
        prepare_physical(PhysicalPreparation {
            actor: wearer,
            revision: 1,
            content_hash: [1; 32],
            player: true,
            weenie: &raw,
            equipment: &rows,
            skills: &[],
            attributes: [10; 6],
            base_attributes: [10; 6],
            qualities: &[],
            enchantments_complete: true,
            maneuvers: vec![PhysicalManeuver {
                style: 1,
                attack_type: 1,
                height: 1,
                minimum_skill: 0,
                motion: 1,
                duration: 1.,
                hooks: vec![PhysicalAttackHook {
                    seconds: 0.5,
                    part: 0,
                }],
            }],
            height: 2.,
            missile: None,
            melee_defense_modifier: 1.,
            missile_defense_modifier: 1.,
        })
        .unwrap(),
    );
    k.register_physical_combat(actor, profile.clone()).unwrap();
    k.register_physical_refresh_source(
        actor,
        Arc::new(PreparedPhysicalRefreshSource {
            actor: wearer,
            weenie: Arc::new(raw),
            equipment,
            qualities: vec![],
            profile,
        }),
    )
    .unwrap();
}

#[test]
fn remote_and_fellow_banes_follow_each_wearers_gear_and_revisions() {
    let (mut k, _) = fellowship();
    equip(&mut k, 1, false);
    equip(&mut k, 2, false);
    for (sequence, group) in [(3, false), (4, true)] {
        k.staff_buff(context(sequence), EntityId(2), group, 8, false)
            .unwrap();
        for wearer in [1, 2] {
            let recipient = wearer == 2 || group;
            assert_eq!(
                k.magic_registry(EntityId(wearer)).unwrap().entries().len(),
                usize::from(recipient)
            );
            for slot in 1..=4 {
                let id = EntityId(wearer * 1000 + slot);
                let active = k.magic_registry(id).unwrap().entries();
                if recipient && slot <= 2 {
                    assert_eq!(active.len(), 1);
                    assert_eq!((active[0].spell, active[0].caster), (101, 1));
                    assert!(k.inventory_item(id).unwrap().revision > 1);
                } else {
                    assert!(active.is_empty());
                    assert_eq!(k.inventory_item(id).unwrap().revision, 1);
                }
            }
        }
    }
}

#[test]
fn stale_second_wearer_rejects_the_whole_fellowship_before_publication() {
    let (mut k, _) = fellowship();
    equip(&mut k, 1, false);
    equip(&mut k, 2, true);
    assert_eq!(
        k.staff_buff(context(3), EntityId(1), true, 8, false),
        Err(StaffError::Stale)
    );
    assert!(k.take_staff_event().is_none());
    assert_eq!(k.pending_magic_events(), 0);
    for id in [1, 2, 1001, 1002, 2001, 2002] {
        assert!(k.magic_registry(EntityId(id)).unwrap().entries().is_empty());
    }
}

//! Pinned Player_Magic.GetCastingPreCheckStatus and DoCastSpell_Inner.
//! Unlearned built-ins check item mana and run without the player's components.
use super::*;
use crate::kernel::magic_components_fixture::{
    component_kernel, context, register_component_caster, spell,
};
use crate::{
    EquipmentManaItem, EquipmentManaRecovery, PreparedActorMagicProgram, PreparedMagicDefinition,
};
use bace_entity::EntityVital;
use bace_inventory::{InventoryContainer, InventoryItem};
const ITEM: EntityId = EntityId(20);
const ACTOR: EntityId = EntityId(1);
const SPELL: u32 = 2072;
fn binding() -> CharacterBinding {
    let c = context(1);
    CharacterBinding {
        actor: c.actor,
        account: c.account,
        session: c.session,
    }
}
fn fixture(current: i32) -> Kernel {
    caster_fixture(current, 48938, 0)
}
fn caster_fixture(current: i32, template: u32, equipped: u32) -> Kernel {
    let mut k = component_kernel(64);
    k.register_inventory_container(InventoryContainer {
        id: ACTOR,
        revision: 1,
        root_owner: Some(ACTOR),
        slots: 10,
        pack_slots: 0,
        burden_limit: 100,
        accessible: true,
        open: false,
        generation: 1,
    })
    .unwrap();
    k.register_inventory_item(InventoryItem {
        id: ITEM,
        revision: 1,
        template,
        stack_key: 1,
        place: ItemPlace::Contained {
            container: ACTOR,
            slot: 0,
            equipped,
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
        valid_wield: 0x1000000,
        incompatible_wield: 0,
        wield_requirements_met: true,
        structure: None,
    })
    .unwrap();
    k.register_equipment_mana(
        binding(),
        EquipmentManaRecovery {
            fresh: false,
            heartbeat: 5.,
            heartbeat_remaining: 5.,
            rating: 0,
            items: vec![EquipmentManaItem {
                item: ITEM,
                name: "Orb".into(),
                current: Some(current),
                maximum: Some(100),
                rate: None,
                affecting: None,
                removals: vec![],
                accumulator: 0.,
                warned: false,
                removal_remaining: None,
            }],
        },
    )
    .unwrap();
    register_component_caster(&mut k);
    k
}
fn source() -> ItemActivation {
    ItemActivation {
        item: ITEM,
        revision: 1,
        template: 48938,
        usable: 0x600008,
        spell: SPELL,
        spellcraft: 1,
        gesture: 0,
        requirements: Default::default(),
    }
}
fn program(k: &Kernel) -> PreparedActorMagicProgram {
    let mut prepared = spell(
        SPELL,
        bace_magic::SpellEffect::Boost {
            vital: bace_magic::Vital::Health,
            minimum: 10,
            maximum: 10,
        },
    );
    prepared.spell.power = 400;
    PreparedActorMagicProgram {
        binding: binding(),
        expected_character_revision: k.characters.get(ACTOR).unwrap().revision(),
        definition: PreparedMagicDefinition {
            spell: prepared,
            mana_modifier: 0,
            metadata: None,
            formula_level: 1,
            category: 1,
            flags: 4,
            target_mask: 16,
        },
        projectile_shapes: vec![],
        portal_templates: vec![],
        destination_cells: vec![],
    }
}
fn begin(k: &mut Kernel, source: ItemActivation, target: EntityId) -> Result<CastChange, E> {
    k.activate_item_spell(
        context(1),
        CastRequest::Targeted {
            target,
            spell: SPELL,
        },
        Box::new(source),
        program(k),
    )
}
fn state(k: &Kernel) -> (u32, u32, i32, u64) {
    (
        k.world.vital(ACTOR, EntityVital::Health).unwrap().current,
        k.world.vital(ACTOR, EntityVital::Mana).unwrap().current,
        k.current_item_mana(binding(), ITEM)
            .unwrap()
            .unwrap()
            .current
            .unwrap(),
        k.inventory_item(ITEM).unwrap().revision,
    )
}
fn advance(k: &mut Kernel) {
    for _ in 0..12 {
        k.step().unwrap();
    }
}
fn staged() -> (Kernel, crate::InventoryReceipt) {
    let mut k = fixture(10);
    let CastChange::Started { cast } = begin(&mut k, source(), ACTOR).unwrap() else {
        panic!("cast not started")
    };
    advance(&mut k);
    let operation = k
        .magic
        .component_operation(ACTOR, cast)
        .expect("pending item placement");
    assert!(k.take_inventory_proposal().is_none());
    let resources = k.pending_magic_resources(operation).unwrap();
    assert_eq!(resources.mana.before, resources.mana.after);
    assert_eq!(resources.item_mana.unwrap().after.current, Some(0));
    assert_eq!(state(&k), (50, 100, 10, 1));
    (
        k,
        crate::InventoryReceipt {
            operation,
            revisions: vec![(ITEM, 2)],
        },
    )
}
#[test]
fn targeted_activation_releases_once_only_after_exact_item_debit() {
    let (mut k, receipt) = staged();
    let mut wrong = receipt.clone();
    wrong.revisions[0].1 += 1;
    assert!(k.confirm_inventory_committed_inner(&wrong).is_err());
    assert_eq!(state(&k), (50, 100, 10, 1));
    k.confirm_inventory_committed_inner(&receipt).unwrap();
    assert_eq!(state(&k), (50, 100, 0, 2));
    assert!(k.confirm_inventory_committed_inner(&receipt).is_err());
    advance(&mut k);
    assert_eq!(state(&k), (60, 100, 0, 2));
    assert_eq!(begin(&mut k, source(), ACTOR), Err(E::StaleSequence));
    assert!(k.magic.prepared_for_actor(ACTOR, SPELL).is_err());
}
#[test]
fn rejected_activation_never_grants_the_effect_or_spends_either_pool() {
    let (mut k, receipt) = staged();
    k.reject_inventory_inner(receipt.operation).unwrap();
    advance(&mut k);
    assert!(k.confirm_inventory_committed_inner(&receipt).is_err());
    assert_eq!(state(&k), (50, 100, 10, 1));
}
#[test]
fn targeted_activation_checks_item_ownership_state_and_balance_before_cast() {
    let mut k = fixture(9);
    assert_eq!(begin(&mut k, source(), ACTOR), Err(E::InsufficientMana));
    assert_eq!(state(&k), (50, 100, 9, 1));
    for (source, target, expected) in [
        (
            ItemActivation {
                revision: 2,
                ..source()
            },
            ACTOR,
            E::OwnershipMismatch,
        ),
        (
            ItemActivation {
                usable: 0x600004,
                ..source()
            },
            ACTOR,
            E::OwnershipMismatch,
        ),
        (
            ItemActivation {
                usable: 0x0a0004,
                ..source()
            },
            EntityId(2),
            E::InvalidTarget,
        ),
        (source(), ITEM, E::InvalidTarget),
    ] {
        let mut k = fixture(90);
        assert_eq!(begin(&mut k, source, target), Err(expected));
        assert_eq!(state(&k), (50, 100, 90, 1));
    }
}

#[test]
fn direct_activation_never_falls_back_to_player_mana_when_the_item_changes_during_motion() {
    let mut k = fixture(10);
    let CastChange::Started { cast } = begin(&mut k, source(), ACTOR).unwrap() else {
        panic!("cast not started")
    };
    // Model the authoritative equipment heartbeat between wind-up and release.
    k.equipment_mana
        .players
        .get_mut(&ACTOR)
        .unwrap()
        .items
        .get_mut(&ITEM)
        .unwrap()
        .current = Some(9);
    advance(&mut k);
    assert_eq!(state(&k), (50, 100, 9, 1));
    assert!(k.magic.component_operation(ACTOR, cast).is_none());
    while let Some(event) = k.take_magic_event() {
        assert!(!matches!(
            event,
            crate::MagicEvent::ComponentsRequired { .. }
        ));
    }
}

#[test]
fn empty_player_pool_does_not_prevent_a_fully_funded_item_spell() {
    let mut k = fixture(10);
    k.world
        .apply_vital_batch(
            &[bace_entity::VitalMutation {
                actor: ACTOR,
                vital: EntityVital::Mana,
                before: 100,
                after: 0,
            }],
            None,
        )
        .unwrap();
    let CastChange::Started { cast } = begin(&mut k, source(), ACTOR).unwrap() else {
        panic!("cast not started")
    };
    advance(&mut k);
    let operation = k.magic.component_operation(ACTOR, cast).unwrap();
    k.confirm_inventory_committed_inner(&crate::InventoryReceipt {
        operation,
        revisions: vec![(ITEM, 2)],
    })
    .unwrap();
    advance(&mut k);
    assert_eq!(state(&k), (60, 0, 0, 2));
}

#[test]
fn replaced_target_before_gesture_completion_does_not_spend_the_item() {
    let mut k = fixture(10);
    let CastChange::Started { cast } = begin(&mut k, source(), ACTOR).unwrap() else {
        panic!("cast not started")
    };
    let old = k.world.combatant_mut(ACTOR).unwrap();
    let mut replacement = bace_entity::Combatant::new(old.profile().clone())
        .unwrap()
        .with_resources(
            old.vital(EntityVital::Stamina),
            old.vital(EntityVital::Mana),
        )
        .unwrap();
    replacement.damage(50).unwrap();
    replacement.set_mode(8);
    replacement.stamp_incarnation(77).unwrap();
    *old = replacement;
    advance(&mut k);
    assert_eq!(state(&k), (50, 100, 10, 1));
    assert!(k.magic.component_operation(ACTOR, cast).is_none());
}

// Player_Use.cs:59-90 and Player_Magic.cs:427-478 at ACE 47edade3.
// These items request a creature ID even though the spell's DAT mask is zero.
#[test]
fn target_selected_for_war_bolt_and_void_ring_survives_until_item_payment() {
    use bace_geometry::Vec3;
    use bace_magic::{MagicSchool, ProjectileShape, ProjectileSpec, SpellEffect};
    use bace_physics::{CollisionShape, CollisionSphere};
    for (template, id, projectile, count, school, shape, equipped) in [
        (
            37540,
            4264,
            37159,
            1,
            MagicSchool::War,
            ProjectileShape::Bolt,
            0x01000000,
        ),
        (
            53332,
            6320,
            43344,
            9,
            MagicSchool::Void,
            ProjectileShape::Ring,
            0,
        ),
        (
            53334,
            6320,
            43344,
            9,
            MagicSchool::Void,
            ProjectileShape::Ring,
            0x01000000,
        ),
    ] {
        let mut k = caster_fixture(100, template, equipped);
        for n in 0..count {
            k.supply_projectile_id(EntityId(1000 + u32::from(n)))
                .unwrap();
        }
        let mut p = program(&k);
        p.definition.target_mask = 0;
        // An absent target mask cannot authorize an unrelated effect.
        assert!(!p.definition.supports_creature_activation());
        p.definition.flags = if count == 1 { 0x81 } else { 3 };
        let prepared = &mut p.definition.spell.spell;
        prepared.school = school;
        prepared.id = id;
        prepared.harmful = true;
        prepared.resistable = true;
        prepared.range_constant = if count == 1 { 100. } else { 4.5 };
        prepared.effect = SpellEffect::Projectile(ProjectileSpec {
            template: projectile,
            shape,
            count,
            radius: 0.1,
            speed: 15.,
            gravity: 0.,
            tracking: true,
            perturbation: Vec3::ZERO,
            lifetime: 30.,
            spread_degrees: if count == 1 { 0. } else { 360. },
            padding: Vec3::ZERO,
            offset: Vec3::ZERO,
            dimensions: [count, 1, 1],
            minimum_damage: 5,
            maximum_damage: 5,
            damage_type: if count == 1 { 2 } else { 1024 },
            enchantment: None,
        });
        let collision = CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::ZERO,
                radius: 0.1,
            }],
            0.,
            0.,
        )
        .unwrap()
        .with_nominal_dimensions(0.1, 0.2)
        .unwrap();
        p.projectile_shapes
            .push((projectile, std::sync::Arc::new(collision)));
        let activation = ItemActivation {
            spell: id,
            template,
            usable: if count == 1 { 0x600004 } else { 0x600008 },
            ..source()
        };
        let CastChange::Started { cast } = k
            .activate_item_spell(
                context(1),
                CastRequest::Targeted {
                    target: EntityId(2),
                    spell: id,
                },
                Box::new(activation),
                p,
            )
            .unwrap()
        else {
            panic!()
        };
        advance(&mut k);
        let operation = k.magic.component_operation(ACTOR, cast).unwrap();
        assert_eq!(state(&k), (50, 100, 100, 1));
        while let Some(e) = k.take_magic_event() {
            assert!(!matches!(e, crate::MagicEvent::ProjectileCreated { .. }));
        }
        k.confirm_inventory_committed_inner(&crate::InventoryReceipt {
            operation,
            revisions: vec![(ITEM, 2)],
        })
        .unwrap();
        advance(&mut k);
        assert_eq!(state(&k), (50, 100, 90, 2));
        let mut created = Vec::new();
        while let Some(e) = k.take_magic_event() {
            if let crate::MagicEvent::ProjectileCreated { velocity, .. } = e {
                created.push(velocity);
            }
        }
        assert_eq!(created.len(), usize::from(count));
        if count == 1 {
            assert!(created[0].y > 0.);
        } else {
            let sum = created.into_iter().fold(Vec3::ZERO, |a, b| a + b);
            assert!(sum.x.abs() < 0.01 && sum.y.abs() < 0.01);
        }
        assert!(k.magic.prepared_for_actor(ACTOR, id).is_err());
    }
}

// ACE 47edade3 Player_Magic.IsInvalidTarget and
// WorldObject_Magic.TryCastItemEnchantment_WithRedirects. The wearer rolls
// resistance once. A failed roll can affect only the current shield.
#[test]
fn rift_orb_redirects_brittlemail_to_the_live_enchantable_shield_only() {
    use bace_magic::{
        EnchantmentRegistry, EnchantmentSpec, MagicDamageProfile, MagicSchool, SpellEffect,
    };
    const WEARER: EntityId = EntityId(2);
    const SHIELD: EntityId = EntityId(21);
    for (target, owner, enchantable, remove_after_gesture, applies) in [
        (ACTOR, WEARER, true, false, false),
        (WEARER, ACTOR, true, false, false),
        (WEARER, WEARER, false, false, false),
        (WEARER, WEARER, true, true, false),
        (WEARER, WEARER, true, false, true),
    ] {
        let mut k = caster_fixture(100, 36229, 0x01000000);
        k.register_inventory_container(InventoryContainer {
            id: WEARER,
            root_owner: Some(WEARER),
            ..*k.inventory_container(ACTOR).unwrap()
        })
        .unwrap();
        k.register_inventory_item(InventoryItem {
            id: SHIELD,
            template: 55,
            valid_wield: 0x00200000,
            place: ItemPlace::Contained {
                container: owner,
                slot: 1,
                equipped: 0x00200000,
            },
            ..k.inventory_item(ITEM).unwrap().clone()
        })
        .unwrap();
        for id in [WEARER, SHIELD] {
            k.register_magic_registry(id, EnchantmentRegistry::new(8).unwrap(), true)
                .unwrap();
        }
        // A fresh acquisition has a new equipment profile and registry,
        // without any prior login-time item targeting information.
        let mut profile = MagicDamageProfile::neutral(false);
        profile.shield_entity = Some(SHIELD.0);
        profile.shield_enchantable = enchantable;
        profile.shield = Some((
            bace_gameplay_api::weapon_combat::PhysicalSkill {
                base: 100,
                current: 100,
                advancement: 2,
            },
            0.,
        ));
        k.register_magic_damage_profile(WEARER, profile).unwrap();
        let mut p = program(&k);
        let d = &mut p.definition;
        d.target_mask = 6;
        d.category = 161;
        d.flags = 0x91;
        d.metadata = Some(Default::default());
        d.spell.spell.id = 2100;
        d.spell.spell.school = MagicSchool::Item;
        d.spell.spell.harmful = true;
        d.spell.spell.resistable = true;
        d.spell.spell.effect = SpellEffect::Enchantment(EnchantmentSpec {
            category: 161,
            power: 325,
            duration: 240.,
            layer: 0,
            stat_type: 36868,
            stat_key: 28,
            value: -220.,
            beneficial: false,
            set_id: None,
        });
        let orb = ItemActivation {
            spell: 2100,
            template: 36229,
            usable: 0x600004,
            spellcraft: 500,
            ..source()
        };
        let result = k.activate_item_spell(
            context(1),
            CastRequest::Targeted {
                target,
                spell: 2100,
            },
            Box::new(orb),
            p,
        );
        if target == ACTOR {
            assert_eq!(result, Err(E::InvalidTarget));
            assert_eq!(state(&k), (50, 100, 100, 1));
            continue;
        }
        let CastChange::Started { cast } = result.unwrap() else {
            panic!()
        };
        advance(&mut k);
        let operation = k.magic.component_operation(ACTOR, cast).unwrap();
        let armor = |k: &Kernel| {
            bace_magic::enchant_physical_quality(
                k.magic_registry(SHIELD).unwrap(),
                4,
                56,
                300.,
                true,
            )
            .unwrap()
            .1
        };
        assert_eq!(armor(&k), 300.);
        assert!(k.magic_registry(SHIELD).unwrap().entries().is_empty());
        if remove_after_gesture {
            k.magic
                .refresh_damage_profile(WEARER, MagicDamageProfile::neutral(false))
                .unwrap();
        }
        if applies {
            k.reserve_magic_registry(SHIELD, true).unwrap();
        }
        k.confirm_inventory_committed_inner(&crate::InventoryReceipt {
            operation,
            revisions: vec![(ITEM, 2)],
        })
        .unwrap();
        if applies {
            advance(&mut k);
            assert_eq!(armor(&k), 300.);
            k.reserve_magic_registry(SHIELD, false).unwrap();
        }
        advance(&mut k);
        assert_eq!(state(&k), (50, 100, 90, 2));
        assert!(k.magic_registry(WEARER).unwrap().entries().is_empty());
        let spells = k.magic_registry(SHIELD).unwrap().entries();
        assert_eq!(spells.len(), usize::from(applies));
        assert_eq!(armor(&k), if applies { 80. } else { 300. });
        if applies {
            assert_eq!((spells[0].spell, spells[0].spec.value), (2100, -220.));
        }
    }
}

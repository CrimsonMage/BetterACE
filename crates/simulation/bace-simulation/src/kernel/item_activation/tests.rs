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
        template: 48938,
        stack_key: 1,
        place: ItemPlace::Contained {
            container: ACTOR,
            slot: 0,
            equipped: 0,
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

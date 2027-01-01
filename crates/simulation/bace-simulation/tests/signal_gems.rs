//! Pinned ACE Gem.ActOnUse, WorldObject_Use.OnActivate and
//! Landblock.EmitSignal with a player source and a real ReceiveLocalSignal VM.
#[allow(dead_code, unused_imports)]
mod magic_common;
use bace_content::{Emote, EmoteAction};
use bace_entity::{EntityProperties, PropertyFamily, PropertyValue};
use bace_gameplay_api::NpcOperation;
use bace_inventory::{
    ActivationObject, ActivationRequirements, InventoryContainer, InventoryItem, ItemPlace,
};
use bace_simulation::{
    HealingKitCommand as C, HealingKitDecision as D, HealingKitError as E, OwnedUiState,
    PreparedSignalGem,
};
use magic_common::*;

const TEXT: &str = "The jewel swirls with a blood red color.";
fn gem_kernel(radius: i32) -> Kernel {
    let mut k = kernel_fixture(32, false, false);
    let owner = EntityId(1);
    k.register_character_ui(
        CharacterBinding {
            account: AccountId(1),
            actor: owner,
            session: SessionId(7),
        },
        OwnedUiState {
            state: Default::default(),
            known_spells: vec![],
            component_templates: vec![],
            entered: true,
        },
    )
    .unwrap();
    k.configure_npc_services_without_catalogs(
        Arc::new(bace_random::RandomRoot::new([8; 32], 1).unwrap()),
        1000,
    )
    .unwrap();
    k.register_inventory_container(InventoryContainer {
        id: owner,
        revision: 1,
        root_owner: Some(owner),
        slots: 4,
        pack_slots: 1,
        burden_limit: 1000,
        accessible: true,
        open: false,
        generation: 1,
    })
    .unwrap();
    for (slot, template) in [(0, 40344), (1, 41945), (2, 40340), (3, 71273)] {
        k.register_inventory_item(InventoryItem {
            id: EntityId(10 + slot),
            revision: 1,
            template,
            stack_key: u64::from(template),
            place: ItemPlace::Contained {
                container: owner,
                slot,
                equipped: 0,
            },
            stack: 1,
            structure: None,
            maximum_stack: 1,
            unit_burden: 0,
            unit_value: 0,
            pack_slot: false,
            is_container: false,
            attuned: true,
            trade_reserved: false,
            active_pet: false,
            unique: false,
            quest_allowed: true,
            valid_wield: 0,
            incompatible_wield: 0,
            wield_requirements_met: true,
        })
        .unwrap();
    }
    let mut props = EntityProperties::new(100).unwrap();
    for (id, value) in [(290, 1), (291, radius)] {
        let change = props
            .propose(PropertyFamily::Int, id, Some(PropertyValue::Int(value)))
            .unwrap();
        props.adopt(change).unwrap();
    }
    let program = bace_emotes::NativeProgram::prepare(
        vec![Emote {
            category: 37,
            probability: 1.,
            quest: Some("usecrystalofspectralblood".into()),
            actions: vec![EmoteAction {
                r#type: 18,
                message: Some("Heard from player.".into()),
                ..Default::default()
            }],
            ..Default::default()
        }],
        Default::default(),
    )
    .unwrap();
    k.register_native_npc_with_properties(EntityId(2), Arc::new(program), 0.6, props)
        .unwrap();
    k
}

fn request(sequence: u32, item: u32) -> C {
    let (template, group, signal) = match item {
        10 => (40344, 50, "UseCrystalofSpectralBlood"),
        11 => (41945, 50, "mhoireflagboss"),
        _ => (40340, 51, "UseSkullofOneThousandTorments"),
    };
    C::SignalGem {
        context: context(sequence),
        correlation: u64::from(sequence),
        event: [sequence as u8; 16],
        item: EntityId(item),
        item_revision: 1,
        profile: Box::new(PreparedSignalGem {
            template,
            seconds: if group == 50 { 3. } else { 10. },
            signal: signal.into(),
            announcement: (item == 10).then(|| TEXT.into()),
            activation: ActivationRequirements {
                cooldown: Some(group),
                object: ActivationObject::RestrictedOlthoi,
                ..Default::default()
            },
        }),
    }
}
fn apply(k: &mut Kernel, c: C) -> Result<D, E> {
    k.enqueue(Command::HealingKit(c)).unwrap();
    k.step().unwrap();
    k.take_healing_kit_outcome().unwrap().result
}

#[test]
fn player_signal_uses_the_owner_location_and_cooldown_across_distinct_gems() {
    let mut k = gem_kernel(100);
    let before = k.inventory_item(EntityId(10)).unwrap().clone();
    let D::Signaled {
        recipients,
        announcement,
    } = apply(&mut k, request(1, 10)).unwrap()
    else {
        panic!()
    };
    assert_eq!(recipients, 1);
    assert_eq!(announcement.as_deref(), Some(TEXT));
    assert!(
        matches!(k.take_magic_event(),Some(MagicEvent::Enchantment{actor,entry})if actor==EntityId(1)&&entry.caster==10&&entry.spell==0x8032&&entry.spec.duration==3.)
    );
    k.step().unwrap();
    let heard = k.take_npc_notification().unwrap();
    assert_eq!(
        (heard.context.source, heard.context.target),
        (EntityId(2), Some(EntityId(1)))
    );
    assert!(matches!(heard.operation,NpcOperation::Text{text,..} if text=="Heard from player."));
    assert!(matches!(apply(&mut k, request(2, 11)), Err(E::Cooldown)));
    assert!(matches!(
        apply(&mut k, request(3, 12)),
        Ok(D::Signaled {
            recipients: 0,
            announcement: None
        })
    ));
    assert!(k.take_npc_notification().is_none());
    for _ in 0..150 {
        step(&mut k);
    }
    assert!(matches!(
        apply(&mut k, request(4, 11)),
        Ok(D::Signaled { recipients: 0, .. })
    ));
    assert!(matches!(apply(&mut k, request(5, 12)), Err(E::Cooldown)));
    assert_eq!(k.inventory_item(EntityId(10)), Some(&before));
    assert!(k.take_inventory_proposal().is_none());
}

#[test]
fn invalid_signal_uses_cannot_emit_or_spend_a_cooldown_and_a_distant_listener_is_skipped() {
    let mut k = gem_kernel(0);
    let mut stale = request(1, 10);
    if let C::SignalGem { item_revision, .. } = &mut stale {
        *item_revision = 9;
    }
    assert!(matches!(apply(&mut k, stale), Err(E::Stale)));
    let mut other = request(2, 10);
    if let C::SignalGem { context, .. } = &mut other {
        context.session = SessionId(8);
    }
    assert!(matches!(apply(&mut k, other), Err(E::Ownership)));
    let mut long = request(3, 10);
    if let C::SignalGem { profile, .. } = &mut long {
        profile.signal = "a".repeat(4097);
    }
    assert!(k.enqueue(Command::HealingKit(long)).is_err());
    assert!(k.magic_registry(EntityId(1)).unwrap().entries().is_empty());
    assert!(matches!(
        apply(&mut k, request(4, 10)),
        Ok(D::Signaled { recipients: 0, .. })
    ));
    k.step().unwrap();
    assert!(k.take_npc_notification().is_none());
}

#[test]
fn tool_sound_requires_fresh_inventory_authority_and_does_not_consume_or_start_a_timer() {
    let mut k = gem_kernel(100);
    let item = EntityId(13);
    let before = k.inventory_item(item).unwrap().clone();
    let sound = |sequence, item_revision| C::CraftToolSound {
        correlation: u64::from(sequence),
        context: context(sequence),
        item,
        item_revision,
        template: 71273,
        sound: 1,
    };
    assert!(matches!(apply(&mut k, sound(1, 2)), Err(E::Stale)));
    assert!(matches!(
        apply(&mut k, sound(2, 1)),
        Ok(D::CraftToolSound {
            item: EntityId(13),
            sound: 1
        })
    ));
    assert!(matches!(apply(&mut k, sound(2, 1)), Err(E::Ownership)));
    assert!(matches!(
        apply(&mut k, sound(3, 1)),
        Ok(D::CraftToolSound { .. })
    ));
    assert_eq!(k.inventory_item(item), Some(&before));
    assert!(k.take_inventory_proposal().is_none());
    assert!(k.take_npc_notification().is_none());
    assert!(k.magic_registry(EntityId(1)).unwrap().entries().is_empty());
}

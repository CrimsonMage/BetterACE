#[allow(dead_code, unused_imports)]
mod magic_common;
use bace_ai::{PetUseRequirements, PetUser};
use bace_inventory::{InventoryContainer, InventoryItem, ItemPlace};
use bace_physics::{CollisionShape, CollisionSphere};
use bace_simulation::{
    InventoryReceipt, PetAction, PetCommand, PetDecision, PetEvent, PreparedPassivePet,
};
use magic_common::*;

fn receipt(ticket: &bace_simulation::InventoryTicket) -> InventoryReceipt {
    InventoryReceipt {
        operation: ticket.operation,
        revisions: ticket
            .proposal
            .changes
            .iter()
            .map(|change| (change.after.id, change.after.revision))
            .collect(),
    }
}

fn setup() -> (Kernel, Arc<PreparedPassivePet>, PetUser) {
    let mut kernel = kernel_fixture(64, false, true);
    kernel
        .register_inventory_container(InventoryContainer {
            id: EntityId(1),
            revision: 1,
            root_owner: Some(EntityId(1)),
            slots: 10,
            pack_slots: 1,
            burden_limit: 1000,
            accessible: true,
            open: false,
            generation: 1,
        })
        .unwrap();
    kernel
        .register_inventory_item(InventoryItem {
            id: EntityId(10),
            revision: 1,
            template: 500,
            stack_key: 1,
            place: ItemPlace::Contained {
                container: EntityId(1),
                slot: 0,
                equipped: 0,
            },
            stack: 1,
            structure: Some(3),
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
            valid_wield: 0,
            incompatible_wield: 0,
            wield_requirements_met: true,
        })
        .unwrap();
    let user = PetUser {
        portal_space: false,
        owns_device: true,
        advancement: 2,
        skill: 0,
        level: 50,
        mastery: 0,
        charges: 3,
        active_combat_pet: false,
        cooldown_active: false,
    };
    kernel.register_pet_owner(EntityId(1), user).unwrap();
    let profile = Arc::new(PreparedPassivePet {
        template: 900,
        owner_spell: None,
        shape: Arc::new(
            CollisionShape::prepare(
                vec![CollisionSphere {
                    center: Vec3::new(0.0, 0.0, 0.2),
                    radius: 0.2,
                }],
                0.0,
                0.1,
            )
            .unwrap()
            .with_nominal_dimensions(0.2, 0.4)
            .unwrap(),
        ),
        capabilities: Capabilities {
            speed: 5.0,
            jump_impulse: 0.0,
        },
        requirements: PetUseRequirements {
            skill_required: false,
            skill_level: 0,
            level: 0,
            mastery: 0,
            unlimited: false,
        },
    });
    (kernel, profile, user)
}

#[test]
fn passive_pet_receipt_and_toggle_stow_have_no_combat_owner() {
    let (mut kernel, profile, user) = setup();
    let pet = EntityId(0x8000_0050);
    kernel
        .enqueue(Command::Pet(PetCommand {
            correlation: 70,
            action: PetAction::SummonPassive {
                context: context(1),
                device: EntityId(10),
                device_revision: 1,
                pet,
                user,
                activation: None,
                profile: profile.clone(),
            },
        }))
        .unwrap();
    step(&mut kernel);
    let proposed = kernel.take_pet_outcome().unwrap();
    let ticket = match proposed.result {
        Ok(PetDecision::Proposed { ticket, .. }) => ticket,
        other => panic!("expected passive proposal: {other:?}"),
    };
    assert!(!kernel.world().contains_identity(pet));
    assert_eq!(ticket.proposal.changes[0].after.structure, Some(2));
    kernel
        .enqueue(Command::Pet(PetCommand {
            correlation: 71,
            action: PetAction::Resolve {
                receipt: receipt(&ticket),
                committed: true,
            },
        }))
        .unwrap();
    step(&mut kernel);
    assert!(matches!(
        kernel.take_pet_outcome().unwrap().result,
        Ok(PetDecision::Resolved {
            committed: true,
            ..
        })
    ));
    assert!(
        matches!(kernel.take_pet_event(), Some(PetEvent::Spawned { pet: id, .. }) if id == pet)
    );
    assert!(kernel.world().combatant(pet).is_none());
    assert_eq!(kernel.pet_owner(pet), Some(EntityId(1)));

    for _ in 0..5 {
        step(&mut kernel);
    }
    assert!(kernel.world().contains_identity(pet));

    kernel
        .enqueue(Command::Pet(PetCommand {
            correlation: 72,
            action: PetAction::SummonPassive {
                context: context(2),
                device: EntityId(10),
                device_revision: 2,
                pet: EntityId(0x8000_0051),
                user,
                activation: None,
                profile,
            },
        }))
        .unwrap();
    step(&mut kernel);
    let operation = match kernel.take_pet_outcome().unwrap().result {
        Ok(PetDecision::Stowing {
            operation: Some(operation),
        }) => operation,
        other => panic!("same device must stow active passive pet: {other:?}"),
    };
    let release = match kernel.take_pet_event() {
        Some(PetEvent::ReleaseProposed { ticket, .. }) => ticket,
        other => panic!("stow requires exact release: {other:?}"),
    };
    assert_eq!(release.operation, operation);
    assert!(kernel.world().contains_identity(pet));
    assert_eq!(release.proposal.changes[0].after.structure, Some(2));
    kernel
        .confirm_inventory_committed(&receipt(&release))
        .unwrap();
    assert!(!kernel.world().contains_identity(pet));
    assert!(
        matches!(kernel.take_pet_event(), Some(PetEvent::Despawned { pet: id, .. }) if id == pet)
    );
}

const TIMER: &str = "PetGolemCastSpellOnOwner";

fn golem_actions() -> Vec<bace_content::Emote> {
    use bace_content::{Emote, EmoteAction};
    let quest_action = |ty| EmoteAction {
        r#type: ty,
        message: Some(TIMER.into()),
        ..Default::default()
    };
    vec![
        Emote {
            category: 5,
            probability: 1.,
            style: Some(0x8000003d),
            substyle: Some(0x41000003),
            actions: vec![quest_action(80)],
            ..Default::default()
        },
        Emote {
            category: 13,
            probability: 1.,
            quest: Some(TIMER.into()),
            actions: vec![
                EmoteAction {
                    r#type: 73,
                    spell_id: Some(4048),
                    ..Default::default()
                },
                quest_action(81),
            ],
            ..Default::default()
        },
    ]
}

fn inspiration() -> Arc<bace_simulation::PreparedMagicDefinition> {
    let mut spell = spell(
        4048,
        SpellEffect::Enchantment(bace_magic::EnchantmentSpec {
            category: 524,
            power: 30,
            duration: 30.,
            layer: 1,
            stat_type: 0x9010,
            stat_key: 39,
            value: 30.,
            beneficial: true,
            set_id: None,
        }),
    );
    spell.spell.school = MagicSchool::Creature;
    Arc::new(bace_simulation::PreparedMagicDefinition {
        spell,
        mana_modifier: 0,
        metadata: Some(bace_magic::EnchantmentMetadata {
            enchantment_category: 12,
            ..Default::default()
        }),
        formula_level: 1,
        category: 524,
        flags: 0,
        target_mask: 0,
    })
}

#[test]
fn a_missing_or_different_stamp_cannot_bypass_the_source_timer() {
    use bace_simulation::PreparedPassivePetSpell as P;
    let mut sets = golem_actions();
    sets[1].actions[1].message = Some("Elsewhere".into());
    assert!(P::prepare(900, &sets, 5., inspiration()).is_err());
    sets[1].actions.pop();
    assert!(P::prepare(900, &sets, 5., inspiration()).is_err());
    let mut sets = golem_actions();
    sets[0].actions[0].delay = 2.;
    assert!(P::prepare(900, &sets, 5., inspiration()).is_err());
    let mut sets = golem_actions();
    sets[1].actions[0].spell_id = Some(4050);
    assert!(P::prepare(900, &sets, 5., inspiration()).is_err());
}

fn enter(kernel: &mut Kernel, owner: EntityId) {
    kernel
        .register_character_ui(
            CharacterBinding {
                session: SessionId(7),
                account: AccountId(1),
                actor: owner,
            },
            bace_simulation::OwnedUiState {
                state: Default::default(),
                known_spells: vec![],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
}

#[test]
fn golem_buffs_its_owner_only_after_commit_and_refreshes_on_its_own_quest_timer() {
    let (mut kernel, mut profile, _) = setup();
    let pet = EntityId(0x8000_0050);
    let owner = EntityId(1);
    let device = EntityId(10);
    enter(&mut kernel, owner);
    Arc::make_mut(&mut profile).owner_spell = Some(Arc::new(
        bace_simulation::PreparedPassivePetSpell::prepare(900, &golem_actions(), 5., inspiration())
            .unwrap(),
    ));
    assert!(matches!(
        kernel.propose_passive_pet(owner, device, pet, profile.clone()),
        Err(bace_simulation::PetError::InvalidProfile)
    ));
    kernel
        .configure_npc_services_with_quests(
            Arc::new(bace_random::RandomRoot::new([8; 32], 1).unwrap()),
            1000,
            vec![(
                TIMER.into(),
                bace_quests::QuestDefinition::new(TIMER, 30, -1),
            )],
        )
        .unwrap();
    let mana = kernel.world().vital(owner, EntityVital::Mana).unwrap();
    let operation = kernel
        .propose_passive_pet(owner, device, pet, profile)
        .unwrap();
    let ticket = kernel.take_inventory_proposal().unwrap();
    assert_eq!(operation, ticket.operation);
    let pulse = |k: &mut Kernel| {
        let events = step(k);
        events.iter().any(|event| {
            matches!(event, MagicEvent::Enchantment {actor,entry}
                if *actor==owner && entry.caster==pet.0 && entry.spell==4048)
        })
    };
    for _ in 0..155 {
        assert!(!pulse(&mut kernel));
    }
    kernel
        .confirm_inventory_committed(&receipt(&ticket))
        .unwrap();
    assert!((0..155).any(|_| pulse(&mut kernel)));
    assert!(kernel.world().combatant(pet).is_none());
    assert!(kernel.npc_quest(owner, TIMER).is_none());
    let registry = kernel.magic_registry(owner).unwrap();
    let cooking = bace_magic::enchantment_modifiers(registry, 0x8010, 39);
    assert_eq!(cooking.len(), 1);
    assert_eq!(cooking[0].spec.value, 30.);
    assert!(bace_magic::enchantment_modifiers(registry, 0x8010, 37).is_empty());
    assert!(
        kernel
            .magic_registry(EntityId(2))
            .unwrap()
            .entries()
            .is_empty()
    );
    assert_eq!(
        kernel.world().vital(owner, EntityVital::Mana).unwrap(),
        mana
    );
    for _ in 0..899 {
        assert!(!pulse(&mut kernel));
    }
    assert!(pulse(&mut kernel));
    assert_eq!(kernel.magic_registry(owner).unwrap().entries().len(), 1);
    assert!(matches!(
        kernel.take_pet_event(),
        Some(PetEvent::Spawned { .. })
    ));
    kernel.request_pet_stow(owner).unwrap();
    let Some(PetEvent::ReleaseProposed { ticket, .. }) = kernel.take_pet_event() else {
        panic!("stow must hold a receipt")
    };
    for _ in 0..1050 {
        assert!(!pulse(&mut kernel));
    }
    kernel
        .confirm_inventory_committed(&receipt(&ticket))
        .unwrap();
    for _ in 0..1050 {
        assert!(!pulse(&mut kernel));
    }
    assert!(kernel.magic_registry(owner).unwrap().entries().is_empty());
}

use bace_simulation::{HealingKitCommand as C, HealingKitDecision as D, HealingKitError as E};

fn mouf(radius: f32) -> Kernel {
    mouf_with_type(radius, None)
}

fn mouf_with_type(radius: f32, creature_type: Option<i32>) -> Kernel {
    use bace_content::{Emote, EmoteAction};
    use bace_simulation::PreparedPassivePetSpell;
    let (mut kernel, mut profile, _) = setup();
    let owner = EntityId(1);
    enter(&mut kernel, owner);
    let cookie = InventoryItem {
        id: EntityId(11),
        template: 4721,
        stack_key: 2,
        place: ItemPlace::Contained {
            container: owner,
            slot: 1,
            equipped: 0,
        },
        structure: None,
        stack: 3,
        maximum_stack: 100,
        ..kernel.inventory_item(EntityId(10)).unwrap().clone()
    };
    kernel.register_inventory_item(cookie).unwrap();
    let mut spell = spell(
        5973,
        SpellEffect::Enchantment(bace_magic::EnchantmentSpec {
            category: 289,
            power: 15,
            duration: 5400.,
            layer: 1,
            stat_type: 0x5008,
            stat_key: 68,
            value: 0.85,
            beneficial: true,
            set_id: None,
        }),
    );
    spell.spell.school = MagicSchool::Life;
    let protection = Arc::new(bace_simulation::PreparedMagicDefinition {
        spell,
        category: 289,
        ..(*inspiration()).clone()
    });
    let give = Emote {
        category: 6,
        probability: 1.,
        weenie_class_id: Some(4721),
        actions: vec![
            EmoteAction {
                r#type: 18,
                message: Some("Mouf takes the cookie and chomps it down!".into()),
                ..Default::default()
            },
            EmoteAction {
                r#type: 73,
                spell_id: Some(5973),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let profile_mut = Arc::make_mut(&mut profile);
    profile_mut.template = 46024;
    profile_mut.owner_spell = Some(Arc::new(
        PreparedPassivePetSpell::prepare_give(46024, creature_type, &[give], radius, protection)
            .unwrap(),
    ));
    kernel
        .propose_passive_pet(owner, EntityId(10), EntityId(0x8000_0050), profile)
        .unwrap();
    let ticket = kernel.take_inventory_proposal().unwrap();
    kernel
        .confirm_inventory_committed(&receipt(&ticket))
        .unwrap();
    step(&mut kernel);
    assert!(matches!(
        kernel.take_pet_event(),
        Some(PetEvent::Spawned { .. })
    ));
    kernel
}

fn give(sequence: u32, actor: u32, item: u32, amount: u32) -> C {
    let context = ActionContext {
        actor: EntityId(actor),
        ..context(sequence)
    };
    C::FeedPet {
        correlation: u64::from(sequence),
        context,
        item: EntityId(item),
        item_revision: 1,
        pet: EntityId(0x8000_0050),
        amount,
    }
}
fn respond(kernel: &mut Kernel, command: C) -> Result<D, E> {
    kernel.enqueue(Command::HealingKit(command)).unwrap();
    step(kernel);
    kernel.take_healing_kit_outcome().unwrap().result
}

#[test]
fn mouf_requires_a_nearby_owner_and_a_valid_cookie_stack() {
    let mut kernel = mouf(3.);
    for _ in 0..155 {
        step(&mut kernel);
    }
    assert!(
        kernel
            .magic_registry(EntityId(1))
            .unwrap()
            .entries()
            .is_empty()
    );
    assert!(matches!(
        respond(&mut kernel, give(1, 2, 11, 1)),
        Err(E::Ownership)
    ));
    assert!(matches!(
        respond(&mut kernel, give(2, 1, 10, 1)),
        Err(E::Ownership)
    ));
    assert!(matches!(
        respond(&mut kernel, give(3, 1, 11, 4)),
        Err(E::Stale)
    ));
    kernel.request_pet_stow(EntityId(1)).unwrap();
    assert!(respond(&mut kernel, give(4, 1, 11, 1)).is_err());
    assert_eq!(kernel.inventory_item(EntityId(11)).unwrap().stack, 3);
    assert!(
        kernel
            .magic_registry(EntityId(1))
            .unwrap()
            .entries()
            .is_empty()
    );
}

#[test]
fn mouf_consumes_one_cookie_and_casts_on_the_owner_only_after_a_matching_receipt() {
    let mut kernel = mouf(3.);
    let owner = EntityId(1);
    let cookie = EntityId(11);
    let D::Proposed(ticket) = respond(&mut kernel, give(1, 1, 11, 3)).unwrap() else {
        panic!()
    };
    assert!(kernel.magic_registry(owner).unwrap().entries().is_empty());
    assert_eq!(kernel.inventory_item(cookie).unwrap().stack, 3);
    assert!(respond(&mut kernel, give(2, 1, 11, 2)).is_err());
    respond(
        &mut kernel,
        C::Reject {
            correlation: 3,
            operation: ticket.operation,
        },
    )
    .unwrap();
    assert!(kernel.magic_registry(owner).unwrap().entries().is_empty());
    assert_eq!(kernel.inventory_item(cookie).unwrap().stack, 3);
    let D::Proposed(ticket) = respond(&mut kernel, give(4, 1, 11, 3)).unwrap() else {
        panic!()
    };
    let commit = C::Commit {
        correlation: 5,
        operation: ticket.operation,
        receipt: Some(receipt(ticket.inventory.as_ref().unwrap())),
    };
    assert!(matches!(
        respond(&mut kernel, commit.clone()),
        Ok(D::Committed(_))
    ));
    assert!(matches!(respond(&mut kernel, commit), Err(E::Receipt)));
    assert_eq!(kernel.inventory_item(cookie).unwrap().stack, 2);
    let [entry] = kernel.magic_registry(owner).unwrap().entries() else {
        panic!()
    };
    assert_eq!((entry.spell, entry.caster), (5973, 0x8000_0050));
    assert_eq!((entry.spec.duration, entry.spec.value), (5400., 0.85));
}

// ACE Player_Inventory.cs:3397–3402 precedes the Give emote and its spell.
#[test]
fn olthoi_owner_can_feed_only_an_olthoi_pet() {
    for creature_type in [None, Some(31), Some(1)] {
        let mut kernel = mouf_with_type(3., creature_type);
        kernel
            .register_social_presence(
                bace_social::SocialPresence {
                    identity: bace_gameplay_api::social::SocialIdentity {
                        character: EntityId(1),
                        account: AccountId(1),
                        name: "Player".into(),
                    },
                    access: 0,
                    online: true,
                    appear_offline: false,
                    afk: false,
                    gagged: false,
                    olthoi: true,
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
                Default::default(),
            )
            .unwrap();
        let result = respond(&mut kernel, give(1, 1, 11, 3));
        if creature_type == Some(1) {
            assert!(matches!(result, Ok(D::Proposed(_))));
        } else {
            assert!(matches!(result, Err(E::Cowers)));
            assert!(kernel.take_inventory_proposal().is_none());
        }
        assert!(
            kernel
                .magic_registry(EntityId(1))
                .unwrap()
                .entries()
                .is_empty()
        );
        assert_eq!(kernel.inventory_item(EntityId(11)).unwrap().stack, 3);
    }
}

// ACE Player_Inventory.cs:3238–3257, 3380–3441. The requested
// stack is checked first. A matching Give takes one on successful arrival.
fn poll_mouf(correlation: u64, cancel: bool) -> C {
    C::PollPetGive {
        context: context(1),
        correlation,
        pet: EntityId(0x8000_0050),
        cancel,
    }
}

#[test]
fn mouf_walks_to_the_pet_before_proposing_one_cookie_and_the_owner_spell() {
    let mut kernel = mouf(0.6);
    assert!(matches!(
        respond(&mut kernel, give(1, 1, 11, 3)),
        Ok(D::Approaching)
    ));
    let actor = EntityId(1);
    assert!(kernel.world().body(actor).unwrap().server_move().is_some());
    for _ in 0..450 {
        assert_eq!(kernel.inventory_item(EntityId(11)).unwrap().stack, 3);
        assert!(kernel.magic_registry(actor).unwrap().entries().is_empty());
        match respond(&mut kernel, poll_mouf(1, false)).unwrap() {
            D::Approaching => continue,
            D::Proposed(ticket) => {
                assert!(kernel.world().body(actor).unwrap().server_move().is_none());
                let command = C::Commit {
                    correlation: 2,
                    operation: ticket.operation,
                    receipt: Some(receipt(ticket.inventory.as_ref().unwrap())),
                };
                assert!(matches!(respond(&mut kernel, command), Ok(D::Committed(_))));
                assert_eq!(kernel.inventory_item(EntityId(11)).unwrap().stack, 2);
                assert_eq!(
                    kernel.magic_registry(actor).unwrap().entries()[0].spell,
                    5973
                );
                assert!(respond(&mut kernel, poll_mouf(1, false)).is_err());
                return;
            }
            other => panic!("{other:?}"),
        }
    }
    panic!("owner never arrived")
}

#[test]
fn mouf_cancellation_or_stow_releases_movement_and_keeps_the_cookie() {
    for stow in [false, true] {
        let mut kernel = mouf(0.6);
        assert!(matches!(
            respond(&mut kernel, give(1, 1, 11, 2)),
            Ok(D::Approaching)
        ));
        let actor = EntityId(1);
        assert!(respond(&mut kernel, poll_mouf(2, true)).is_err());
        assert!(kernel.world().body(actor).unwrap().server_move().is_some());
        if stow {
            kernel.request_pet_stow(actor).unwrap();
        }
        assert!(matches!(
            respond(&mut kernel, poll_mouf(1, !stow)),
            Err(E::MotionDisrupted)
        ));
        assert!(kernel.world().body(actor).unwrap().server_move().is_none());
        assert_eq!(kernel.inventory_item(EntityId(11)).unwrap().stack, 3);
        assert!(kernel.magic_registry(actor).unwrap().entries().is_empty());
        assert!(respond(&mut kernel, poll_mouf(1, false)).is_err());
    }
}

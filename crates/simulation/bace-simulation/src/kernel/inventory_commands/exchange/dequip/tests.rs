//! Exercise the exchange reservation itself without relying on a network peer.
//! Geometry and the full combat profiles are covered by the real DAT adapter.
use super::*;
use crate::{
    InventoryReceipt, PreparedEquipmentItemEffects, PreparedGeneratorEnchantment,
    PreparedItemExperience,
};
use bace_character::{
    CharacterProgression, CharacterServiceState, ProgressionTables, RankTable, TraitProgress,
    TraitState, VitalFormula,
};
use bace_entity::{Actor, Combatant, CombatantProfile, VitalPool};
use bace_gameplay_api::{
    AttributeId, ProgressionTarget, SessionId, SkillAdvancement, TraitDetails, VitalId,
};
use bace_geometry::{Aabb, Vec3};
use bace_inventory::{InventoryContainer, InventoryItem};
use bace_magic::{EnchantmentEntry, EnchantmentRegistry, EnchantmentSpec, MagicSchool};
use bace_motion::Capabilities;
use bace_physics::{Body, SyntheticScene};
use bace_types::{AccountId, CellId};

fn binding(id: u32) -> CharacterBinding {
    CharacterBinding {
        actor: EntityId(id),
        account: AccountId(u64::from(id)),
        session: SessionId(u64::from(id)),
    }
}
fn progression() -> CharacterProgression {
    let table = RankTable::new(&[0, 100]).unwrap();
    let tables = Arc::new(ProgressionTables {
        attributes: table.clone(),
        vitals: table.clone(),
        trained_skills: table.clone(),
        specialized_skills: table,
    });
    let state = |target, details| TraitState {
        progress: TraitProgress {
            target,
            experience_spent: 0,
            advancement: SkillAdvancement::Inactive,
        },
        details,
    };
    let mut traits = (1..=6)
        .map(|id| {
            state(
                ProgressionTarget::Attribute(AttributeId::try_from(id).unwrap()),
                TraitDetails::Attribute {
                    starting_value: 100,
                },
            )
        })
        .collect::<Vec<_>>();
    traits.extend([1, 3, 5].map(|id| {
        state(
            ProgressionTarget::Vital(VitalId::try_from(id).unwrap()),
            TraitDetails::Vital {
                starting_value: 100,
                current: 100,
            },
        )
    }));
    CharacterProgression::with_state(&traits, tables, 0, 0).unwrap()
}
fn effect(target: EntityId, item: EntityId) -> PreparedGeneratorEnchantment {
    PreparedGeneratorEnchantment {
        target,
        entry: EnchantmentEntry {
            spell: if target == item { 101 } else { 102 },
            caster: item.0,
            school: if target == item {
                MagicSchool::Item
            } else {
                MagicSchool::Life
            },
            spec: EnchantmentSpec {
                category: 1,
                power: 1,
                duration: -1.,
                layer: 1,
                stat_type: 0,
                stat_key: 0,
                value: 1.,
                beneficial: true,
                set_id: None,
            },
            start_time: 0.,
            is_set_spell: false,
            is_level8_aura: false,
            metadata: Default::default(),
        },
    }
}
fn fixture() -> (
    Kernel,
    [CharacterBinding; 2],
    [PreparedEquipmentEffectInputs; 2],
) {
    let cell = CellId(1);
    let mut world = bace_world::World::default();
    world
        .register_scene(
            cell,
            SyntheticScene::new(
                0.,
                Aabb::new(Vec3::new(-10., -10., -1.), Vec3::new(10., 10., 20.)).unwrap(),
                vec![],
            )
            .unwrap(),
        )
        .unwrap();
    let parties = [binding(1), binding(2)];
    for b in parties {
        let body = Body::spawn(
            world.scene(cell).unwrap(),
            Vec3::new(2. * b.actor.0 as f32, 0., 0.5),
            0.5,
            Capabilities {
                speed: 5.,
                jump_impulse: 5.,
            },
        )
        .unwrap();
        world
            .insert(Actor {
                id: b.actor,
                cell,
                body,
            })
            .unwrap();
        let resource = Some(VitalPool {
            current: 100,
            maximum: 100,
        });
        let mut actor = Combatant::new(CombatantProfile {
            maximum_health: 110,
            melee_damage: 1,
            melee_range: 2.,
            attack_duration: 1.,
            strike_offsets: vec![0.5],
            player: true,
        })
        .unwrap()
        .with_resources(resource, resource)
        .unwrap();
        actor.set_mode(1);
        world.register_combatant(b.actor, actor).unwrap();
    }
    let mut k = Kernel::with_gameplay_limits(world, 32, 4, 64).unwrap();
    let inputs = parties.map(|b| {
        let actor = b.actor;
        k.register_character(b, progression()).unwrap();
        k.register_npc_character_services(
            actor,
            CharacterServiceState {
                level: 100,
                total_experience: 0,
                titles: vec![],
                enlightenment: 0,
                sanctuary: None,
                total_skill_credits: None,
            },
            bace_quests::ContractRegistry::restore(vec![]).unwrap(),
        )
        .unwrap();
        k.register_character_ui(
            b,
            crate::OwnedUiState {
                state: Default::default(),
                known_spells: vec![],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
        k.register_inventory_container(InventoryContainer {
            id: actor,
            revision: 1,
            root_owner: Some(actor),
            slots: 8,
            pack_slots: 2,
            burden_limit: 100,
            accessible: true,
            open: false,
            generation: 1,
        })
        .unwrap();
        let item = EntityId(0x80000030 + actor.0);
        k.register_inventory_item(InventoryItem {
            id: item,
            revision: 1,
            template: 100,
            structure: None,
            stack_key: 100,
            place: ItemPlace::Contained {
                container: actor,
                slot: 0,
                equipped: 0x800000,
            },
            stack: 10,
            maximum_stack: 100,
            unit_burden: 1,
            unit_value: 1,
            pack_slot: false,
            is_container: false,
            attuned: false,
            trade_reserved: false,
            active_pet: false,
            unique: false,
            quest_allowed: true,
            valid_wield: 0x800000,
            incompatible_wield: 0,
            wield_requirements_met: true,
        })
        .unwrap();
        let experience = PreparedItemExperience {
            actor,
            item,
            name: "Arrow".into(),
            experience: None,
            set: None,
            set_uses_item_levels: false,
            equipment_order: 1,
        };
        k.register_item_experience(experience.clone()).unwrap();
        k.vital_inputs.insert(
            actor,
            crate::PreparedVitalInputs {
                formulas: [VitalFormula {
                    enabled: false,
                    divisor: 0,
                    attribute1: 0,
                    attribute2: 0,
                }; 3],
                equipped_health: vec![(item, 10)],
            },
        );
        let removals = [actor, item].map(|target| {
            let row = effect(target, item);
            let registry = EnchantmentRegistry::restore(32, 1, vec![row.entry.clone()]).unwrap();
            k.register_magic_registry(target, registry, target == actor)
                .unwrap();
            row
        });
        PreparedEquipmentEffectInputs {
            actor,
            before_revision: k.characters.get(actor).unwrap().revision(),
            items: vec![PreparedEquipmentItemEffects {
                item,
                experience,
                before_revision: 1,
                speech: None,
                mana: None,
                current_mana: None,
                affecting: None,
                gear_health: Some(10),
                activation: Default::default(),
                removals: removals.into(),
                activations: vec![],
            }],
        }
    });
    (k, parties, inputs)
}

fn reserve(k: &mut Kernel, parties: [CharacterBinding; 2], split: bool) -> InventoryReceipt {
    let actors = parties.map(|b| b.actor);
    let items = k.inventory.items().cloned().collect::<Vec<_>>();
    let containers = k.inventory.containers().copied().collect::<Vec<_>>();
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    let first = view
        .exchange_offer(actors[0], items[0].id, split.then_some(9))
        .unwrap();
    let second = if split {
        vec![]
    } else {
        vec![view.exchange_offer(actors[1], items[1].id, None).unwrap()]
    };
    let fresh = split.then(|| InventoryItem {
        id: EntityId(0x80000120),
        revision: 0,
        stack: 9,
        place: ItemPlace::World,
        ..items[0].clone()
    });
    let plan = view
        .propose_exchange(actors, [&[first], &second], fresh)
        .unwrap();
    if !split {
        k.inventory_commands.trades.open(parties, 1).unwrap();
    }
    let mut hold = k
        .prepare_exchange_ownership(parties, !split, &plan.transfers)
        .unwrap();
    let operation = k
        .stage_inventory(actors[0], |inventory| {
            inventory.reserve(actors[0], plan.proposal)
        })
        .unwrap();
    k.inventory.claim(operation).unwrap();
    hold.dequips = k
        .reserve_exchange_dequips(parties, operation, &plan.transfers)
        .unwrap();
    assert_eq!(hold.wearers().len(), if split { 1 } else { 2 });
    k.inventory_commands.exchange_holds.insert(operation, hold);
    InventoryReceipt {
        operation,
        revisions: k
            .inventory
            .pending_ticket(operation)
            .unwrap()
            .proposal
            .changes
            .iter()
            .map(|c| (c.after.id, c.after.revision))
            .collect(),
    }
}

#[test]
fn two_worn_offers_require_both_owners_and_profiles_and_rollback_restores_both() {
    let (mut k, parties, inputs) = fixture();
    let receipt = reserve(&mut k, parties, false);
    let operation = receipt.operation;
    let command = |action| ExchangeCommand {
        parties,
        sequence: 0,
        action,
    };
    for (b, input) in parties.iter().zip(&inputs) {
        assert!(k.world.has_reserved_vitals(b.actor));
        let op = crate::PlayerSnapshotOperation::Inventory(operation);
        assert!(
            k.read_player_operation_snapshot(*b, op, input.before_revision)
                .is_ok()
        );
        assert!(
            k.read_player_operation_snapshot(*b, op, input.before_revision + 1)
                .is_err()
        );
    }
    assert!(
        k.exchange_command(command(A::Commit(receipt.clone())))
            .is_err()
    );
    let mut stale = inputs.clone();
    stale[1].before_revision += 1;
    assert!(
        k.exchange_command(command(A::PrepareEffects {
            operation,
            inputs: stale.into()
        }))
        .is_err()
    );
    let D::Effects(views) = k
        .exchange_command(command(A::PrepareEffects {
            operation,
            inputs: inputs.clone().into(),
        }))
        .unwrap()
    else {
        panic!("missing effects")
    };
    for (v, input) in views.iter().zip(&inputs) {
        assert_eq!(v.binding.actor, input.actor);
        assert_eq!(v.ticket.proposal.changes.len(), 1);
        assert!(v.equipment_health_update);
        let patch = v.equipment.as_ref().unwrap();
        assert_eq!(patch.minimum_vital_maxima, Some([100; 3]));
        assert_eq!(patch.registries.len(), 2);
        for p in &patch.registries {
            assert!(p.after.is_empty());
            assert_eq!(v.enchantments[&p.actor], p.before);
            assert_eq!(k.magic.registry(p.actor).unwrap().entries(), p.before);
        }
        assert!(patch.item_experience[0].after.is_some());
    }
    assert!(k.exchange_command(command(A::Commit(receipt))).is_err());
    assert!(matches!(
        k.exchange_command(command(A::Reject(operation))),
        Ok(D::Notice(N::RolledBack))
    ));
    for input in inputs {
        assert!(!k.world.has_reserved_vitals(input.actor));
        assert_eq!(k.characters.equipment_operation(input.actor), None);
        assert_eq!(
            k.characters.get(input.actor).unwrap().revision(),
            input.before_revision
        );
        assert_eq!(k.inventory.equipped_items(input.actor).count(), 1);
        assert_eq!(k.magic.registry(input.actor).unwrap().entries().len(), 1);
        assert!(!k.magic.registry_reserved(input.actor));
    }
}

#[test]
fn partial_gift_keeps_the_worn_remainder_and_its_spells() {
    let (mut k, parties, [sender, _]) = fixture();
    let receipt = reserve(&mut k, parties, true);
    let operation = receipt.operation;
    let D::Effects(views) = k
        .prepare_exchange_effects(parties, operation, vec![sender])
        .unwrap()
    else {
        panic!("missing retained profile")
    };
    let view = &views[0];
    assert_eq!(view.ticket.proposal.changes[0].after.stack, 1);
    assert_eq!(view.equipment_triggers().count(), 0);
    assert!(!view.equipment_health_update);
    let patch = view.equipment.as_ref().unwrap();
    assert!(patch.registries.is_empty() && patch.properties.is_empty());
    assert_eq!(patch.minimum_vital_maxima, None);
    assert!(patch.item_experience[0].after.is_some());
    assert!(!k.world.has_reserved_vitals(parties[1].actor));
    assert!(
        k.prepare_exchange_effects(parties, operation, vec![])
            .is_err()
    );
    k.exchange_command(ExchangeCommand {
        parties,
        sequence: 0,
        action: A::Reject(operation),
    })
    .unwrap();
    assert_eq!(
        k.inventory
            .equipped_items(parties[0].actor)
            .next()
            .unwrap()
            .stack,
        10
    );
}

fn give_active_mana(k: &mut Kernel, input: &mut PreparedEquipmentEffectInputs) {
    let row = &mut input.items[0];
    let mana = crate::EquipmentManaItem {
        item: row.item,
        name: "Arrow".into(),
        current: Some(12),
        maximum: Some(50),
        rate: Some(-1.),
        affecting: Some(true),
        removals: vec![(input.actor, 102), (row.item, 101)],
        accumulator: 0.25,
        warned: false,
        removal_remaining: None,
    };
    row.current_mana = mana.current;
    row.affecting = mana.affecting;
    row.mana = Some(mana.clone());
    k.equipment_mana.players.insert(
        input.actor,
        crate::equipment_mana::EquipmentManaPlayer {
            entry_cleanup: false,
            heartbeat: 5.,
            rating: 0,
            next: 1.,
            items: BTreeMap::from([(row.item, mana)]),
            removals: Default::default(),
            changes: vec![],
            due: vec![],
        },
    );
}

#[test]
fn rejected_second_offer_does_not_publish_either_wearers_spells_or_mana() {
    let (mut k, parties, mut inputs) = fixture();
    for input in &mut inputs {
        give_active_mana(&mut k, input);
    }
    let receipt = reserve(&mut k, parties, false);
    let op = receipt.operation;
    let mut missing = inputs.clone();
    missing[1].items[0].removals.clear();
    assert!(
        k.prepare_exchange_effects(parties, op, missing.into())
            .is_err()
    );
    let mut stale = inputs.clone();
    stale[1].items[0].gear_health = None;
    assert!(
        k.prepare_exchange_effects(parties, op, stale.into())
            .is_err()
    );
    let D::Effects(views) = k
        .prepare_exchange_effects(parties, op, inputs.clone().into())
        .unwrap()
    else {
        panic!("missing provisional effects");
    };
    for view in views {
        let patch = view.equipment.as_ref().unwrap();
        let (_, before, after) = &patch.mana[0];
        assert_eq!(before.as_ref().unwrap().affecting, Some(true));
        assert_eq!(after.as_ref().unwrap().affecting, None);
    }
    assert!(k.prepare_exchange_physical(parties, op, vec![]).is_err());
    k.exchange_command(ExchangeCommand {
        parties,
        sequence: 0,
        action: A::Reject(op),
    })
    .unwrap();
    for input in inputs {
        let row = &input.items[0];
        assert_eq!(
            k.equipment_mana_snapshot(input.actor).unwrap().items,
            [row.mana.clone().unwrap()]
        );
        for id in [row.item, input.actor] {
            assert_eq!(k.magic.registry(id).unwrap().entries().len(), 1);
        }
        assert!(k.inventory.owned(input.actor, row.item));
    }
}

fn auto_handin(
    k: &mut Kernel,
    owner: CharacterBinding,
    npc: CharacterBinding,
    item: EntityId,
    count: u32,
) -> (crate::NpcHandInTicket, InventoryReceipt) {
    use bace_entity::{EntityProperties, PropertyFamily, PropertyValue};
    let mut flags = EntityProperties::new(100).unwrap();
    let change = flags
        .propose(PropertyFamily::Bool, 79, Some(PropertyValue::Bool(true)))
        .unwrap();
    flags.adopt(change).unwrap();
    k.world.register_properties(npc.actor, flags).unwrap();
    k.configure_npc_services(
        Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
        1000,
        vec![],
        bace_world_events::Events::prepare(vec![], false).unwrap(),
    )
    .unwrap();
    k.register_native_npc(
        npc.actor,
        Arc::new(
            bace_emotes::NativeProgram::prepare(vec![], bace_emotes::NativeLimits::default())
                .unwrap(),
        ),
        3.,
    )
    .unwrap();
    let ticket = k
        .prepare_npc_handin(crate::NpcHandInRequest {
            context: bace_gameplay_api::ActionContext {
                actor: owner.actor,
                account: owner.account,
                session: owner.session,
                sequence: 1,
            },
            source: npc.actor,
            item,
            item_attunement: Some((1, 0)),
            contents: Default::default(),
            count,
            event: [55; 16],
            operation: 77,
        })
        .unwrap();
    let operation = ticket.inventory.operation;
    let receipt = InventoryReceipt {
        operation,
        revisions: ticket
            .inventory
            .proposal
            .changes
            .iter()
            .map(|c| (c.after.id, c.after.revision))
            .collect(),
    };
    (ticket, receipt)
}

// ACE 47edade3 Player_Inventory.cs:3417–3477,3555–3606. Auto-accept
// consumes the selected count. No temporary bag slot or split GUID is needed.
#[test]
fn npc_accepted_worn_stack_deactivates_only_the_last_unit_and_waits_for_profile() {
    for count in [9, 10] {
        let (mut k, [owner, npc], [mut inputs, other]) = fixture();
        give_active_mana(&mut k, &mut inputs);
        let item = inputs.items[0].item;
        let (ticket, receipt) = auto_handin(&mut k, owner, npc, item, count);
        let operation = receipt.operation;
        assert_eq!(ticket.accepted_count, count);
        assert_eq!(
            k.characters.equipment_operation(owner.actor),
            Some(operation)
        );
        assert!(
            k.read_player_operation_snapshot(
                owner,
                crate::PlayerSnapshotOperation::NpcHandIn { operation },
                ticket.character_revision
            )
            .is_ok()
        );
        assert!(k.prepare_npc_handin_effects(operation, other).is_err());
        let view = k
            .prepare_npc_handin_effects(operation, inputs.clone())
            .unwrap();
        assert_eq!(view.ticket, ticket.inventory);
        assert!(
            matches!(view.request, InventoryRequest::Move { item:id, container, .. } if id == item && container == npc.actor)
        );
        let patch = view.equipment.as_ref().unwrap();
        if count == 10 {
            assert_eq!(
                view.equipment_triggers().collect::<Vec<_>>(),
                [(item, 100, bace_emotes::ItemTrigger::Unwield)]
            );
            assert_eq!(patch.registries.len(), 2);
            assert!(patch.registries.iter().all(|r| r.after.is_empty()));
            assert!(patch.mana[0].2.is_none());
            assert!(patch.item_experience[0].after.is_none());
            assert_eq!(patch.minimum_vital_maxima, Some([100; 3]));
        } else {
            assert_eq!(view.equipment_triggers().count(), 0);
            assert_eq!(view.ticket.proposal.changes[0].after.stack, 1);
            assert!(
                patch.mana.is_empty() && patch.registries.is_empty() && patch.properties.is_empty()
            );
            assert!(patch.item_experience[0].after.is_some());
        }
        assert!(k.confirm_npc_handin_committed(&ticket, &receipt).is_err());
        k.reject_npc_handin(&ticket).unwrap();
        assert!(k.prepare_npc_handin_effects(operation, inputs).is_err());
        assert!(!k.world.has_reserved_vitals(owner.actor));
        assert!(!k.inventory.reserved(owner.actor));
        assert_eq!(k.characters.equipment_operation(owner.actor), None);
        assert_eq!(
            k.inventory
                .equipped_items(owner.actor)
                .next()
                .unwrap()
                .stack,
            10
        );
        assert_eq!(k.magic.registry(owner.actor).unwrap().entries().len(), 1);
        assert_eq!(k.magic.registry(item).unwrap().entries().len(), 1);
        assert_eq!(
            k.equipment_mana_snapshot(owner.actor).unwrap().items[0].affecting,
            Some(true)
        );
    }
}

#[test]
fn npc_source_retry_requires_the_same_item_receipt_after_inventory_adoption() {
    let (mut k, [owner, npc], [inputs, _]) = fixture();
    let mut carried = k.inventory.item(inputs.items[0].item).unwrap().clone();
    let item = EntityId(0x80000199);
    carried.id = item;
    carried.place = ItemPlace::Contained {
        container: owner.actor,
        slot: 0,
        equipped: 0,
    };
    k.register_inventory_item(carried).unwrap();
    let (ticket, receipt) = auto_handin(&mut k, owner, npc, item, 9);
    // Pause at the source restoration boundary after the inventory
    // reservation was consumed. Retrying must never consume a second time.
    k.confirm_inventory_committed_inner(&receipt).unwrap();
    k.npcs.handins.get_mut(&receipt.operation).unwrap().1 = true;
    let mut wrong = receipt.clone();
    wrong.revisions[0].1 += 1;
    assert!(k.confirm_npc_handin_committed(&ticket, &wrong).is_err());
    wrong.revisions.clear();
    assert!(k.confirm_npc_handin_committed(&ticket, &wrong).is_err());
    wrong.revisions.extend_from_slice(&receipt.revisions);
    wrong.revisions.extend_from_slice(&receipt.revisions);
    assert!(k.confirm_npc_handin_committed(&ticket, &wrong).is_err());
    k.confirm_npc_handin_committed(&ticket, &receipt).unwrap();
    assert_eq!(k.inventory.item(item).unwrap().stack, 1);
    assert!(k.confirm_npc_handin_committed(&ticket, &receipt).is_err());
}

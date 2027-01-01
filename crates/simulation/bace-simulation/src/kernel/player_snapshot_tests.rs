use super::*;
use crate::kernel::magic_components_fixture as common;
use bace_entity::EntityVital;
fn binding() -> CharacterBinding {
    CharacterBinding {
        actor: EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(7),
    }
}
#[test]
fn captures_accepted_state_without_transferring_or_following_later_mutations() {
    let mut k = common::component_kernel(16);
    let before = k.read_player_snapshot(binding()).unwrap();
    assert!(k.has_characters());
    k.world
        .apply_vital_batch(
            &[bace_entity::VitalMutation {
                actor: EntityId(1),
                vital: EntityVital::Mana,
                before: 100,
                after: 90,
            }],
            None,
        )
        .unwrap();
    let after = k.read_player_snapshot(binding()).unwrap();
    assert_eq!(before.world().vitals[2].unwrap().current, 100);
    assert_eq!(after.world().vitals[2].unwrap().current, 90);
    assert!(
        after.character().progression().revision() > before.character().progression().revision()
    );
    assert!(k.has_characters());
    let mut wrong = binding();
    wrong.session = bace_gameplay_api::SessionId(8);
    assert!(matches!(
        k.read_player_snapshot(wrong),
        Err(CharacterRegistrationError::OwnershipMismatch)
    ));
}
#[test]
fn full_snapshot_outbox_retains_next_request_and_physics_ticks() {
    let mut k = common::component_kernel(crate::PLAYER_SNAPSHOT_BATCH + 1);
    let batch = crate::PLAYER_SNAPSHOT_BATCH as u64;
    let request = |correlation| {
        Command::PlayerSnapshot(crate::PlayerSnapshotRequest {
            correlation,
            operation: None,
            binding: binding(),
        })
    };
    for correlation in 1..=batch {
        assert!(k.try_enqueue(request(correlation)).is_ok());
    }
    // The fixture's input queue holds 32 commands. Retry the same request
    // once that queue drains and the snapshot outbox is full.
    let pending = k.try_enqueue(request(batch + 1)).unwrap_err();
    k.step().unwrap();
    assert_eq!(k.player_snapshot_outcomes.len(), batch as usize);
    assert!(k.try_enqueue(pending).is_ok());
    let tick = k.tick;
    k.step().unwrap();
    assert_eq!(k.tick, tick + 1);
    for correlation in 1..=batch {
        assert_eq!(
            k.take_player_snapshot_outcome().unwrap().correlation,
            correlation
        );
    }
    k.step().unwrap();
    assert_eq!(
        k.take_player_snapshot_outcome().unwrap().correlation,
        batch + 1
    );
    assert!(k.has_characters());
    assert!(!k.has_player_snapshot_work());
}

#[test]
fn operation_capture_requires_exact_reservation_domain_id_and_revision() {
    use crate::PlayerSnapshotOperation as O;
    let mut k = common::component_kernel(16);
    let before = k.read_player_snapshot(binding()).unwrap();
    let revision = before.character().progression().revision();
    k.characters.reserve_death(binding().actor, 9).unwrap();
    assert!(matches!(
        k.read_player_snapshot(binding()),
        Err(CharacterRegistrationError::DurabilityPending)
    ));
    for (operation, revision) in [
        (O::PlayerDeath(8), revision),
        (O::Allegiance(9), revision),
        (O::StaffSpell(9), revision),
        (O::Skill(9), revision),
        (O::PlayerDeath(9), revision + 1),
    ] {
        assert!(matches!(
            k.read_player_operation_snapshot(binding(), operation, revision),
            Err(CharacterRegistrationError::DurabilityPending)
        ));
    }
    let capture = k
        .read_player_operation_snapshot(binding(), O::PlayerDeath(9), revision)
        .unwrap();
    assert_eq!(capture.operation(), Some((O::PlayerDeath(9), revision)));
    assert_eq!(capture.world(), before.world());
    assert!(k.take_player_state(binding()).is_err());
    k.characters.release_death(binding().actor, 9).unwrap();
    assert!(
        k.read_player_operation_snapshot(binding(), O::PlayerDeath(9), revision)
            .is_err()
    );
    assert!(k.read_player_snapshot(binding()).is_ok());
}

#[test]
fn carried_inventory_capture_defers_only_its_own_players_age_revision() {
    use crate::{
        InventoryCommand, InventoryCommandKind, InventoryDecision, InventoryPreparedRequest,
    };
    use bace_character::{ProgressionTables, RankTable, TraitProgress};
    use bace_gameplay_api::{AttributeId, InventoryRequest, ProgressionTarget, SkillAdvancement};
    use bace_inventory::{InventoryAuthority, InventoryContainer, InventoryItem, ItemPlace};

    let mut k = common::component_kernel(16);
    let first = binding();
    let second = CharacterBinding {
        actor: EntityId(2),
        account: bace_types::AccountId(2),
        session: bace_gameplay_api::SessionId(8),
    };
    let table = RankTable::new(&[0, 10, 100]).unwrap();
    let progression = CharacterProgression::new(
        &[TraitProgress {
            target: ProgressionTarget::Attribute(AttributeId::Strength),
            experience_spent: 0,
            advancement: SkillAdvancement::Inactive,
        }],
        std::sync::Arc::new(ProgressionTables {
            attributes: table.clone(),
            vitals: table.clone(),
            trained_skills: table.clone(),
            specialized_skills: table,
        }),
        100,
        0,
    )
    .unwrap();
    k.register_character(second, progression).unwrap();
    for actor in [first.actor, second.actor] {
        k.social.chat_eligibility.insert(
            actor,
            (
                bace_social::ChatEligibility {
                    player_age_seconds: 40,
                    ..Default::default()
                },
                0,
            ),
        );
    }
    let second_before = k.character(second.actor).unwrap().revision();
    k.register_inventory_container(InventoryContainer {
        id: first.actor,
        revision: 1,
        root_owner: Some(first.actor),
        slots: 10,
        pack_slots: 1,
        burden_limit: 1000,
        accessible: true,
        open: true,
        generation: 1,
    })
    .unwrap();
    let items = [EntityId(0x80000001), EntityId(0x80000002)];
    for (slot, id) in items.into_iter().enumerate() {
        k.register_inventory_item(InventoryItem {
            id,
            revision: 1,
            template: 12748,
            structure: None,
            stack_key: 1,
            place: ItemPlace::Contained {
                container: first.actor,
                slot: slot as u32,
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
            valid_wield: 0,
            incompatible_wield: 0,
            wield_requirements_met: true,
        })
        .unwrap();
    }
    k.handle_inventory_command(InventoryCommand {
        correlation: 1,
        kind: InventoryCommandKind::ProposeOwned(Box::new(InventoryPreparedRequest {
            context: common::context(1),
            request: InventoryRequest::Move {
                item: items[1],
                container: first.actor,
                placement: 0,
            },
            authority: InventoryAuthority {
                actor: first.actor,
                busy: false,
                in_range: false,
                clear_path: false,
                geometry_ready: false,
                drop_validated: false,
                source_view: None,
                destination_view: None,
                new_item: None,
            },
            split: None,
            drop: None,
        })),
    })
    .unwrap();
    let InventoryDecision::Proposed(held) = k.take_inventory_outcome().unwrap().result.unwrap()
    else {
        panic!("carried inventory proposal");
    };
    k.tick = 60;
    let captured = k
        .read_player_operation_snapshot(
            first,
            crate::PlayerSnapshotOperation::Inventory(held.ticket.operation),
            held.actor_revision,
        )
        .unwrap();
    assert_eq!(captured.chat_age(), Some(40));
    assert_eq!(
        captured.character().progression().revision(),
        held.actor_revision
    );
    let other = k.read_player_snapshot(second).unwrap();
    assert_eq!(other.chat_age(), Some(42));
    assert_eq!(
        other.character().progression().revision(),
        second_before + 1
    );
    k.handle_inventory_command(InventoryCommand {
        correlation: 2,
        kind: InventoryCommandKind::Reject {
            operation: held.ticket.operation,
        },
    })
    .unwrap();
    assert!(matches!(
        k.take_inventory_outcome().unwrap().result,
        Ok(InventoryDecision::Rejected { .. })
    ));
    let after = k.read_player_snapshot(first).unwrap();
    assert_eq!(after.chat_age(), Some(42));
    assert_eq!(
        after.character().progression().revision(),
        held.actor_revision + 1
    );
}

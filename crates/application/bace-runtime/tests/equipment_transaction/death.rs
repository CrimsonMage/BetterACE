//! Approved DAT regression. Lose an equipped Training Spadone on death,
//! then verify that the replacement profile and property use one receipt.
use bace_runtime::{
    game_inventory::FrozenInventoryItem,
    game_login::LoadedPlayer,
    player_death_preparation::{DeathEquipmentInput, PlayerDeathPreparationInput},
    region_activation::VerifiedRegionAssets,
};
use bace_simulation::*;
use bace_storage_codec::{ItemSaveV4, PackGeneration};
use bace_types::EntityId;
use std::sync::Arc;

pub(super) fn exercise(
    kernel: &mut Kernel,
    loaded: &LoadedPlayer,
    assets: &mut VerifiedRegionAssets,
    generation: &PackGeneration,
    geometry: &bace_physics::GeometryRegion,
    items: [ItemSaveV4; 2],
) {
    let binding = loaded.binding;
    let actor = binding.actor;
    let weapon = EntityId(items[1].entity.object_id);
    let mut items = items
        .into_iter()
        .map(|i| FrozenInventoryItem {
            corpse: None,
            source_destination: None,
            construction: i.construction.clone(),
            enchantments: i.enchantments.clone(),
            entity: i.entity.clone(),
            placement: Some(i.placement.clone()),
            persisted_version: 1,
        })
        .collect::<Vec<_>>();
    kernel
        .configure_player_death_random(
            Arc::new(bace_random::RandomRoot::new([9; 32], 1).unwrap()),
            7,
        )
        .unwrap();
    kernel
        .register_vitae_template(bace_magic::EnchantmentEntry {
            spell: 666,
            caster: binding.actor.0,
            school: bace_magic::MagicSchool::Life,
            spec: bace_magic::EnchantmentSpec {
                category: 204,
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
        })
        .unwrap();
    kernel
        .apply_recall_command(RecallCommand::Die {
            context: bace_gameplay_api::ActionContext {
                actor,
                account: binding.account,
                session: binding.session,
                sequence: 6,
            },
        })
        .unwrap();
    let mut death = None;
    for _ in 0..500 {
        kernel.step().unwrap();
        while kernel.take_recall_event().is_some() {}
        if let Some(PlayerDeathEvent::Prepare {
            operation,
            before_revision,
            ..
        }) = kernel.take_player_death_event()
        {
            death = Some((operation, before_revision));
            break;
        }
    }
    let (operation, before_revision) = death.expect("accepted /die");
    let token = kernel.world().source_motion_token(actor).unwrap();
    let entry = kernel.world().actor_state(actor).unwrap().1;
    assert!(matches!(
        kernel.read_player_operation_snapshot(
            binding,
            PlayerSnapshotOperation::PlayerDeath(operation),
            before_revision,
        ),
        Err(CharacterRegistrationError::DurabilityPending)
    ));
    for _ in 0..500 {
        if kernel
            .world()
            .death_motion_complete(actor, token, entry.epoch())
        {
            break;
        }
        kernel.step().unwrap();
    }
    let end = kernel.world().actor_state(actor).unwrap().1;
    assert!(
        kernel
            .world()
            .death_motion_complete(actor, token, entry.epoch())
    );
    // The authored root changes this fixture's y from 0.5 to about 0.0016.
    // A corpse made at the first pose cannot pass the exact world check later.
    assert_ne!(entry.position(), end.position());
    assert!(end.grounded());
    assert_eq!(end.velocity(), bace_geometry::Vec3::ZERO);
    let snapshot = kernel
        .read_player_operation_snapshot(
            binding,
            PlayerSnapshotOperation::PlayerDeath(operation),
            before_revision,
        )
        .unwrap();
    // The intervening pack moves can shift earlier siblings. Use the
    // accepted slot and revision just as the online baseline service does.
    for item in &mut items {
        let live = snapshot
            .items()
            .iter()
            .find(|p| p.id.0 == item.entity.object_id)
            .unwrap();
        let bace_inventory::ItemPlace::Contained {
            container,
            slot,
            equipped,
        } = live.place
        else {
            panic!("expected owned gear")
        };
        item.entity.mutation_revision = live.revision;
        item.placement = Some(bace_storage_codec::ItemPlacementV2::Contained {
            container: container.0,
            slot,
            equipped,
            pack_slot: live.pack_slot,
        });
    }
    let player = bace_runtime::player_saves::freeze_player_operation_baseline(
        &loaded.player,
        &snapshot,
        PlayerSnapshotOperation::PlayerDeath(operation),
        before_revision,
        20000,
    )
    .unwrap();
    let candidate = assets
        .prepare_player_death(PlayerDeathPreparationInput {
            operation,
            player: &player,
            snapshot: &snapshot,
            items: &items,
            generation,
            geometry,
            identities: &[EntityId(0x80000095)],
            killer: None,
            instantiation: None,
            olthoi: None,
        })
        .unwrap();
    kernel
        .prepare_player_death(candidate.prepared)
        .map_err(|e| e.0)
        .unwrap();
    let ticket = kernel.take_player_death_proposal().unwrap();
    assert_eq!(ticket.animation_ticks, 63);
    assert!(ticket.corpse_items.contains(&weapon));
    assert_eq!(ticket.gear_health, Some(0));
    let receipt = PlayerDeathReceipt {
        actor,
        operation,
        after_revision: ticket.after_revision,
        inventory: InventoryReceipt {
            operation: ticket.inventory.operation,
            revisions: ticket
                .inventory
                .proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        },
    };
    assert_eq!(
        kernel.confirm_player_death_committed_at(&receipt, 100000),
        Err(PlayerDeathError::MissingAssets)
    );
    let prepared = assets
        .prepare_surviving_equipment(DeathEquipmentInput {
            ticket: &ticket,
            snapshot: &snapshot,
            player: &player,
            items,
            generation,
            projectile_shapes: &Default::default(),
        })
        .unwrap();
    let mut stale = prepared.clone();
    stale.before_revision += 1;
    let stage = |kernel: &mut Kernel, prepared| {
        kernel
            .apply_player_death_command(PlayerDeathCommand::PrepareEquipment {
                operation,
                prepared: Box::new(prepared),
            })
            .map_err(|(e, _)| e)
    };
    assert_eq!(stage(kernel, stale), Err(PlayerDeathError::Stale));
    stage(kernel, prepared).unwrap();
    let mut wrong = receipt.clone();
    wrong.inventory.revisions[0].1 += 1;
    assert_eq!(
        kernel.confirm_player_death_committed_at(&wrong, 100000),
        Err(PlayerDeathError::Receipt)
    );
    assert_eq!(
        kernel.physical_combat_profile(actor).unwrap().equipment[0].entity,
        weapon.0
    );
    kernel
        .confirm_player_death_committed_at(&receipt, 100000)
        .unwrap();
    let mut starts = 0;
    for _ in 0..500 {
        kernel.step().unwrap();
        while let Some(event) = kernel.take_player_death_event() {
            if let PlayerDeathEvent::Started { motion, .. } = event {
                assert_eq!(motion, 0x40000011);
                starts += 1;
            }
        }
        if !kernel.player_death_pending(actor) {
            break;
        }
    }
    assert!(
        !kernel.player_death_pending(actor),
        "blocked {:?}, motion {:?}, pending {:?}, dest {:?}, animation ticks {:?}",
        kernel.player_death_blocked(actor),
        kernel.world().source_motion_state(actor),
        kernel.world().pending_actor_motion_event(actor),
        kernel
            .world()
            .validate_teleport_batch(&[ticket.destination]),
        ticket.animation_ticks
    );
    assert_eq!(starts, 1);
    let profile = kernel.physical_combat_profile(actor).unwrap();
    assert!(profile.equipment.is_empty());
    assert!(profile.main.is_none());
    assert!(
        kernel
            .world()
            .properties(actor)
            .unwrap()
            .get(bace_entity::PropertyFamily::Int, 379)
            .is_none()
    );
}

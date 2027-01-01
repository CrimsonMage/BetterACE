//! Shared death equipment model and source-ordered dequip messages.
//! Commit the final roster once, even when several removals share a death.
use super::equipped_no_corpse::retained_equipment_matches;
use super::*;
use crate::inventory_equipment_output::EquipmentVisibilityUpdate;
use bace_inventory::{ItemChange, ItemPlace};
use bace_replication::{InventoryProjection as P, SequenceKind};
use bace_simulation::{DeathDropOrigin, DeathDropReceipt};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use bace_wire::PropertyValue;

const SELECTABLE: u32 = 0x0370_0000; // pinned ACE EquipMask.Selectable

pub(super) fn exact_selected_equipped(
    actor: EntityId,
    corpse: EntityId,
    drop: DeathDropReceipt,
    changes: &[ItemChange],
    committed: &[bace_persistence::SaveSnapshot],
) -> Result<Option<ItemSaveV5>, String> {
    if drop.source != drop.dropped
        || drop.amount == 0
        || drop.wielded_location == 0
        || !matches!(
            drop.origin,
            DeathDropOrigin::Wield | DeathDropOrigin::SlipperyWield
        )
    {
        return Ok(None);
    }
    let Some(change) = changes.iter().find(|c| c.after.id == drop.source) else {
        return Err("equipped death change absent".into());
    };
    let Some(before) = &change.before else {
        return Err("equipped death prior item absent".into());
    };
    if !matches!(before.place, ItemPlace::Contained { container, equipped, .. } if container == actor && equipped == drop.wielded_location)
        || !matches!(change.after.place, ItemPlace::Contained { container, equipped: 0, .. } if container == corpse)
        || before.id != drop.source
        || before.template != change.after.template
        || before.stack != drop.amount
        || change.after.stack != drop.amount
        || before.is_container
        || before.revision.checked_add(1) != Some(change.after.revision)
    {
        return Ok(None);
    }
    let row = committed
        .iter()
        .find(|row| row.object_id == drop.source.0)
        .ok_or("equipped death committed row absent")?;
    let saved = ItemSaveV5::decode(&row.bytes).map_err(|e| e.to_string())?;
    let ItemPlace::Contained { slot, .. } = change.after.place else {
        unreachable!();
    };
    if row.expected_version <= 0
        || row.mutation_revision != change.after.revision
        || saved.entity.object_id != drop.source.0
        || saved.entity.mutation_revision != change.after.revision
        || saved.entity.state.weenie_id != before.template
        || saved.placement
            != (ItemPlacementV2::Contained {
                container: corpse.0,
                slot,
                pack_slot: change.after.pack_slot,
                equipped: 0,
            })
    {
        return Err("equipped death durable item identity/placement mismatch".into());
    }
    let ints = &saved.entity.state.properties.ints;
    let stack = ints.iter().find(|v| v.id == 12).map_or(1, |v| v.value);
    let bonded = ints.iter().find(|v| v.id == 33).map_or(0, |v| v.value);
    if u32::try_from(stack).ok() != Some(drop.amount)
        || bonded
            != if drop.origin == DeathDropOrigin::SlipperyWield {
                -1
            } else {
                0
            }
    {
        return Err("equipped death quantity or bonded flag mismatch".into());
    }
    Ok(Some(saved))
}

pub(super) fn source_steps<'a>(
    actor: EntityId,
    item: EntityId,
    wielded_location: u32,
    model: &'a bace_wire::ObjectModel,
    burden: i32,
) -> (Vec<P<'a>>, Vec<usize>) {
    let mut steps = Vec::new();
    let mut public = Vec::new();
    // Creature_Equipment.TryDequipObjectWithBroadcasting precedes the
    // Player_Inventory private EnqueueSend list. Only its first sound and
    // ObjDesc are observer broadcasts; the later Unwield sound is private.
    if wielded_location & SELECTABLE != 0 {
        public.push(steps.len());
        steps.push(P::Effect(bace_wire::CombatEffect::Sound {
            object_id: actor.0,
            sound_id: 0x8d,
            volume: 1.0,
        }));
    }
    public.push(steps.len());
    steps.push(P::Appearance { item: actor, model });
    steps.push(P::Property {
        item,
        property: 3,
        value: PropertyValue::InstanceId(0),
    });
    steps.push(P::Property {
        item,
        property: 10,
        value: PropertyValue::Int(0),
    });
    steps.push(P::Pickup(item));
    steps.push(P::Effect(bace_wire::CombatEffect::Sound {
        object_id: actor.0,
        sound_id: 0x8d,
        volume: 1.0,
    }));
    steps.push(P::Delete(item));
    steps.push(P::PrivateProperty {
        property: 5,
        value: PropertyValue::Int(burden),
    });
    (steps, public)
}

impl GameRuntime {
    pub(super) fn prepare_death_equipment(
        &mut self,
        operation: u64,
        lost: &[EntityId],
    ) -> Result<Option<EquipmentVisibilityUpdate>, String> {
        let Some(DeathDelivery {
            work:
                DeathDeliveryWork::Completed {
                    completion,
                    before,
                    appearance,
                    ..
                },
            ..
        }) = self.deaths.deliveries.front()
        else {
            return Err("death equipment owner absent".into());
        };
        let ticket = &completion.work.ticket;
        let actor = ticket.actor;
        let before_revision = ticket.before_revision;
        let after_revision = ticket.after_revision;
        if operation != ticket.operation
            || actor != completion.work.binding.actor
            || lost.iter().any(|id| {
                let prior = ticket
                    .inventory
                    .proposal
                    .changes
                    .iter()
                    .find(|c| c.after.id == *id)
                    .and_then(|c| c.before.as_ref());
                prior.is_none() || prior != before.items().iter().find(|item| item.id == *id)
            })
        {
            return Err("death equipment prior item mismatch".into());
        }
        let Some(replica) = self.players.replication(actor) else {
            return Ok(None);
        };
        let key = replica.key;
        if replica.binding != completion.work.binding
            || key.generation != completion.work.binding.session.0
            || lost
                .iter()
                .any(|id| !replica.item_properties.contains_key(id))
        {
            return Ok(None);
        }
        let instance_sequence = replica.properties.current(SequenceKind::ObjectInstance, 0);
        let player = self
            .online_saves
            .baseline(actor.0)
            .ok_or("death equipped committed player absent")?
            .0;
        if player.player.entity.mutation_revision != after_revision {
            return Err("death equipped committed player revision mismatch".into());
        }
        let items = self.online_saves.equipped_inventory_baselines(actor.0);
        if items.len() > 64 || !retained_equipment_matches(actor, before.items(), lost, &items) {
            return Ok(None);
        }
        let equipment = items
            .iter()
            .map(|item| {
                (
                    item.entity.object_id,
                    &item.entity.state,
                    match item.placement {
                        ItemPlacementV2::Contained { equipped, .. } => equipped,
                        _ => 0,
                    },
                )
            })
            .collect::<Vec<_>>();
        let chargen = self
            .character_assets
            .as_ref()
            .ok_or("death equipped chargen absent")?;
        let assets = appearance.borrowed(chargen.char_gen());
        let (children, attachments) =
            crate::player_entry::prepare_entry_attachments(actor.0, &equipment, false)?;
        let model = crate::player_entry::prepare_player_model(
            &player.player.entity.state,
            &equipment
                .iter()
                .map(|(_, state, _)| *state)
                .collect::<Vec<_>>(),
            crate::player_entry::PlayerAppearanceOptions {
                show_helm: player.player.metadata.options2 & 0x100000 != 0,
                show_cloak: player.player.metadata.options2 & 0x800000 != 0,
                default_hair_texture: player.player.metadata.default_hair_texture,
                hair_texture: player.player.metadata.hair_texture,
            },
            &assets,
        )?
        .model;
        let mut descriptions = Vec::new();
        for attachment in attachments
            .iter()
            .filter(|attachment| attachment.parent.is_some())
        {
            let source = &items
                .iter()
                .find(|item| item.entity.object_id == attachment.item)
                .ok_or("death retained attachment source missing")?
                .entity
                .state;
            let sequences = replica
                .item_properties
                .get(&EntityId(attachment.item))
                .ok_or("death retained attachment sequence missing")?;
            let mut state =
                crate::game_runtime::inventory::output::contained_state(source, sequences);
            state.parent = attachment.parent;
            state.movement = Some(bace_wire::PhysicsMovement::AnimationFrame(
                attachment.placement,
            ));
            descriptions.push(Arc::new(crate::player_entry::prepare_entry_object(
                attachment.item,
                source,
                crate::player_entry::prepare_item_model(source, &assets)?,
                state,
            )?));
        }
        let update = EquipmentVisibilityUpdate {
            actor,
            operation,
            before_revision,
            after_revision,
            incarnation: key.generation,
            instance_sequence,
            model,
            children,
            descriptions,
        };
        Ok(Some(update))
    }
}

impl GameRuntime {
    pub(super) fn publish_death_inventory(
        &mut self,
        binding: bace_gameplay_api::CharacterBinding,
        steps: &[P<'_>],
        public: Vec<usize>,
        removed: &[EntityId],
        update: Option<&EquipmentVisibilityUpdate>,
    ) -> Result<bool, String> {
        let actor = binding.actor;
        let max = self.limits.message_bytes;
        let objects = bace_wire::ObjectCodecLimits {
            max_message_bytes: max,
            max_model_entries: 255,
            max_children: 128,
            max_restrictions: 1024,
            max_motion_commands: 32,
            max_string_bytes: 4096,
        };
        let limits = BatchLimits {
            max_messages: steps.len(),
            max_bytes: 1024 * 1024,
            max_message_bytes: max,
            max_string_bytes: 4096,
        };
        // Check every packet and canonical counter on proposal copies before
        // replacing the accepted appearance. A retained retry sees the same
        // visibility receipt even if later reliable capacity is unavailable.
        let replica = self
            .players
            .replication(actor)
            .ok_or("death inventory replica disappeared")?;
        let key = replica.key;
        let mut proposed_items = replica
            .item_properties
            .iter()
            .map(|(id, sequences)| (*id, sequences.proposal_copy()))
            .collect();
        let mut proposed_actor = replica.properties.proposal_copy();
        let projected =
            bace_replication::EventSequencer::new(binding, replica.events.next_sequence())
                .project_inventory_with_actor(
                    binding,
                    steps,
                    &mut proposed_items,
                    Some(&mut proposed_actor),
                    objects,
                    limits,
                )
                .map_err(|e| format!("death inventory preflight retained: {e:?}"))?;
        let observer_bytes = public.iter().try_fold(0usize, |sum, index| {
            sum.checked_add(projected.messages[*index].bytes.len())
        });
        if observer_bytes.is_none_or(|bytes| !self.observer_room(1, bytes)) {
            return Ok(false);
        }
        if let Some(update) = update {
            match self.visibility.service.replace_equipment_blueprint(update) {
                Ok(()) => {}
                Err(crate::visibility_service::VisibilityServiceError::Capacity) => {
                    return Ok(false);
                }
                Err(error) => {
                    return Err(format!("death inventory appearance retained: {error:?}"));
                }
            }
        }
        let replica = self
            .players
            .replication(actor)
            .ok_or("death inventory replica disappeared")?;
        let batch = replica
            .events
            .project_inventory_with_actor(
                binding,
                steps,
                &mut replica.item_properties,
                Some(&mut replica.properties),
                objects,
                limits,
            )
            .map_err(|e| format!("death inventory projection retained: {e:?}"))?;
        let observers = public
            .into_iter()
            .map(|index| batch.messages[index].clone())
            .collect::<Vec<_>>();
        for id in removed {
            replica.item_properties.remove(id);
        }
        if !observers.is_empty() {
            self.retain_observer_messages(vec![(actor, observers)])?;
            if update.is_some() {
                self.mark_last_observer_visibility_reset();
            }
        }
        self.network_output.push_back(
            crate::game_messages::session_batch_command(key, batch)
                .map_err(|error| error.to_string())?,
        );
        Ok(true)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use bace_content::WeenieV1;
    use bace_inventory::InventoryItem;
    use bace_storage_codec::{EntitySaveV1, ItemSaveV2, ItemSaveV3, ItemSaveV4};
    use std::collections::BTreeMap;

    pub(in super::super) fn fixture() -> (
        EntityId,
        EntityId,
        DeathDropReceipt,
        Vec<ItemChange>,
        Vec<bace_persistence::SaveSnapshot>,
    ) {
        let actor = EntityId(0x5000_0001);
        let corpse = EntityId(0x8000_0010);
        let item = EntityId(0x8000_0021);
        let before = InventoryItem {
            structure: None,
            id: item,
            revision: 1,
            template: 100,
            stack_key: 2,
            place: ItemPlace::Contained {
                container: actor,
                slot: 0,
                equipped: 0x0010_0000,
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
        };
        let mut after = before.clone();
        after.place = ItemPlace::Contained {
            container: corpse,
            slot: 1,
            equipped: 0,
        };
        after.revision = 2;
        let saved = ItemSaveV5 {
            source_destination: None,
            previous: ItemSaveV4 {
                previous: ItemSaveV3 {
                    previous: ItemSaveV2 {
                        entity: EntitySaveV1 {
                            object_id: item.0,
                            template_revision: 1,
                            mutation_revision: 2,
                            state: WeenieV1 {
                                schema_version: 1,
                                weenie_id: 100,
                                class_name: "equipped death item".into(),
                                weenie_type: 1,
                                last_modified: None,
                                properties: Default::default(),
                            },
                        },
                        placement: ItemPlacementV2::Contained {
                            container: corpse.0,
                            slot: 1,
                            pack_slot: false,
                            equipped: 0,
                        },
                    },
                    enchantments: vec![],
                },
                construction: None,
            },
        };
        (
            actor,
            corpse,
            DeathDropReceipt {
                source: item,
                dropped: item,
                amount: 1,
                origin: DeathDropOrigin::Wield,
                wielded_location: 0x0010_0000,
                burden_after: 1,
            },
            vec![ItemChange {
                before: Some(before),
                after,
            }],
            vec![bace_persistence::SaveSnapshot {
                object_id: item.0,
                mutation_revision: 2,
                expected_version: 1,
                bytes: saved.encode().unwrap(),
            }],
        )
    }

    #[test]
    fn selected_equipped_corpse_requires_exact_v5_owner_and_revision() {
        let (actor, corpse, drop, changes, mut rows) = fixture();
        assert!(
            exact_selected_equipped(actor, corpse, drop, &changes, &rows)
                .unwrap()
                .is_some()
        );
        rows[0].expected_version = 0;
        assert!(exact_selected_equipped(actor, corpse, drop, &changes, &rows).is_err());
        rows[0].expected_version = 1;
        let mut saved = ItemSaveV5::decode(&rows[0].bytes).unwrap();
        saved.placement = ItemPlacementV2::Contained {
            container: corpse.0,
            slot: 2,
            pack_slot: false,
            equipped: 0,
        };
        rows[0].bytes = saved.encode().unwrap();
        assert!(exact_selected_equipped(actor, corpse, drop, &changes, &rows).is_err());
        let mut wrong_mask = drop;
        wrong_mask.wielded_location = 0x0020_0000;
        assert!(
            exact_selected_equipped(actor, corpse, wrong_mask, &changes, &rows)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn pinned_corpse_dequip_broadcast_and_private_order() {
        // ACE 47edade Player_Death.CalculateDeathItems →
        // Creature_Equipment.TryDequipObjectWithBroadcasting →
        // Player_Inventory.TryDequipObjectWithNetworking(ToCorpseOnDeath).
        let model = bace_wire::ObjectModel::default();
        let (steps, public) = source_steps(
            EntityId(0x5000_0001),
            EntityId(0x8000_0021),
            0x0010_0000,
            &model,
            40,
        );
        let tags = steps
            .iter()
            .map(|step| match step {
                P::Effect(bace_wire::CombatEffect::Sound { .. }) => "sound",
                P::Appearance { .. } => "objdesc",
                P::Property { property: 3, .. } => "wielder",
                P::Property { property: 10, .. } => "wield_location",
                P::Pickup(_) => "pickup",
                P::Delete(_) => "delete",
                P::PrivateProperty { property: 5, .. } => "burden",
                _ => "unexpected",
            })
            .collect::<Vec<_>>();
        assert_eq!(
            tags,
            [
                "sound",
                "objdesc",
                "wielder",
                "wield_location",
                "pickup",
                "sound",
                "delete",
                "burden",
            ]
        );
        assert_eq!(public, [0, 1]);
        let (nonselectable, public) =
            source_steps(EntityId(0x5000_0001), EntityId(0x8000_0021), 1, &model, 40);
        assert_eq!(nonselectable.len(), 7);
        assert_eq!(public, [0]);

        let binding = bace_gameplay_api::CharacterBinding {
            actor: EntityId(0x5000_0001),
            account: bace_types::AccountId(1),
            session: bace_gameplay_api::SessionId(1),
        };
        let mut events = bace_replication::EventSequencer::new(binding, 7);
        let mut actor = bace_replication::Sequences::new(10).unwrap();
        let item = EntityId(0x8000_0021);
        let mut items = BTreeMap::from([(item, bace_replication::Sequences::new(10).unwrap())]);
        let batch = events
            .project_inventory_with_actor(
                binding,
                &steps,
                &mut items,
                Some(&mut actor),
                bace_wire::ObjectCodecLimits {
                    max_message_bytes: 4096,
                    max_model_entries: 255,
                    max_children: 128,
                    max_restrictions: 1024,
                    max_motion_commands: 32,
                    max_string_bytes: 4096,
                },
                BatchLimits {
                    max_messages: steps.len(),
                    max_bytes: 32768,
                    max_message_bytes: 4096,
                    max_string_bytes: 4096,
                },
            )
            .unwrap();
        assert_eq!(batch.messages.len(), 8);
        assert_eq!(
            batch.messages.iter().map(|m| m.queue).collect::<Vec<_>>(),
            [10, 10, 9, 9, 10, 10, 10, 9]
        );
        assert_eq!(items[&item].current(SequenceKind::PropertyInstanceId, 3), 0);
        assert_eq!(items[&item].current(SequenceKind::PropertyInt, 10), 0);
        assert_eq!(items[&item].current(SequenceKind::ObjectPosition, 0), 1);
        assert_eq!(actor.current(SequenceKind::ObjectVisualDesc, 0), 1);
        assert_eq!(actor.current(SequenceKind::PropertyInt, 5), 0);
    }
}

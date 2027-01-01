//! Packet order and observer visibility for a single corpse transaction.
use super::*;
use crate::inventory_equipment_output::EquipmentVisibilityUpdate;
use bace_simulation::{DeathInventoryTranscript, PlayerDeathTicket};

pub(super) struct LossMessages<'a> {
    pub steps: Vec<P<'a>>,
    pub public: Vec<usize>,
    pub removed: Vec<EntityId>,
    pub required_sequences: Vec<EntityId>,
}
pub(super) fn prepare<'a>(
    ticket: &PlayerDeathTicket,
    transcript: &DeathInventoryTranscript,
    update: Option<&'a EquipmentVisibilityUpdate>,
    set_messages: &'a [(EntityId, sets::SetMessage)],
) -> Result<LossMessages<'a>, String> {
    let mut steps = Vec::new();
    let mut public = Vec::new();
    // Removing a container is one private inventory message. Retire the
    // child counters as well, without inventing separate loss messages.
    let mut removed: Vec<_> = ticket
        .inventory
        .proposal
        .changes
        .iter()
        .filter(|c| c.after.place == bace_inventory::ItemPlace::Removed)
        .map(|c| c.after.id)
        .collect();
    let mut required_sequences = Vec::new();
    // HandleDestroyBonded calls TryConsumeFromInventoryWithNetworking
    // before SpendCurrency or selected item removal in pinned ACE.
    for destroyed in &transcript.destroyed {
        let change = ticket
            .inventory
            .proposal
            .changes
            .iter()
            .find(|change| change.after.id == destroyed.item)
            .ok_or("death destroyed item change absent")?;
        let before = change
            .before
            .as_ref()
            .ok_or("death destroyed item source absent")?;
        let bace_inventory::ItemPlace::Contained { equipped, .. } = before.place else {
            return Err("death destroyed source owner absent".into());
        };
        if equipped != 0 {
            receipt::append_dequip(
                ticket,
                destroyed.item,
                equipped,
                destroyed.burden_after,
                update,
                set_messages,
                &mut steps,
                &mut public,
            )?;
            required_sequences.push(destroyed.item);
        } else {
            steps.push(P::Remove(destroyed.item));
            steps.push(P::PrivateProperty {
                property: 5,
                value: PropertyValue::Int(burden(destroyed.burden_after)?),
            });
        }
    }
    for source in transcript
        .coin_sources
        .iter()
        .filter(|source| !source.whole)
    {
        let change = ticket
            .inventory
            .proposal
            .changes
            .iter()
            .find(|change| change.after.id == source.source)
            .ok_or("death partial coin change absent")?;
        if change.before.as_ref().is_none_or(|before| {
            before.stack != source.before
                || before.template != 273
                || !receipt::retained_stack(change)
        }) || change.after.template != 273
            || change.after.stack != source.after
        {
            return Err("death partial coin receipt mismatch".into());
        }
        steps.push(P::Stack {
            item: source.source,
            quantity: source.after,
            value: source
                .after
                .checked_mul(change.after.unit_value)
                .ok_or("death coin stack value overflow")?,
        });
        steps.push(P::PrivateProperty {
            property: 5,
            value: PropertyValue::Int(burden(source.burden_after)?),
        });
    }
    for source in transcript.coin_sources.iter().filter(|source| source.whole) {
        let change = ticket
            .inventory
            .proposal
            .changes
            .iter()
            .find(|change| change.after.id == source.source)
            .ok_or("death whole coin change absent")?;
        if change
            .before
            .as_ref()
            .is_none_or(|before| before.stack != source.before || before.template != 273)
            || change.after.template != 273
            || if transcript.pyreals_destroyed {
                change.after.place != bace_inventory::ItemPlace::Removed || change.after.stack != 0
            } else {
                !matches!(change.after.place, bace_inventory::ItemPlace::Contained { container, .. } if container == ticket.corpse)
            }
        {
            return Err("death whole coin receipt mismatch".into());
        }
        public.push(steps.len());
        steps.push(P::Container {
            item: source.source,
            value: 0,
        });
        steps.push(P::Remove(source.source));
        steps.push(P::PrivateProperty {
            property: 5,
            value: PropertyValue::Int(burden(source.burden_after)?),
        });
        steps.push(P::PrivateProperty {
            property: 20,
            value: PropertyValue::Int(
                i32::try_from(source.coin_value_after).map_err(|_| "death coin value overflow")?,
            ),
        });
        if !transcript.pyreals_destroyed {
            removed.push(source.source);
        }
        required_sequences.push(source.source);
    }
    if transcript.coin_sources.iter().any(|source| !source.whole) {
        // The fresh partial stack was never in the player's inventory, so
        // SpendCurrency's failed removal recalculates CoinValue once,
        // including when whole stacks were removed earlier in its loop.
        let value = transcript
            .coin_sources
            .iter()
            .map(|source| source.coin_value_after)
            .min()
            .ok_or("death partial coin source absent")?;
        steps.push(P::PrivateProperty {
            property: 20,
            value: PropertyValue::Int(
                i32::try_from(value).map_err(|_| "death coin value overflow")?,
            ),
        });
    }
    for drop in &transcript.drops {
        let change = ticket
            .inventory
            .proposal
            .changes
            .iter()
            .find(|change| change.after.id == drop.source)
            .ok_or("death selected item change absent")?;
        if !matches!(change.before.as_ref().map(|i|i.place),
                Some(bace_inventory::ItemPlace::Contained { equipped,.. }) if equipped == drop.wielded_location)
        {
            return Err("death selected item origin mismatch".into());
        }
        match drop.origin {
            DeathDropOrigin::Split => {
                if !receipt::retained_stack(change)
                        || drop.amount != 1 || drop.source == drop.dropped
                        || !ticket.inventory.proposal.changes.iter().any(|fresh|
                            fresh.before.is_none() && fresh.after.id == drop.dropped
                            && fresh.after.template == change.after.template
                            && fresh.after.stack == drop.amount
                            && matches!(fresh.after.place, bace_inventory::ItemPlace::Contained { container, equipped:0,.. } if container == ticket.corpse))
                        || change.after.stack.checked_add(drop.amount)
                        != change.before.as_ref().map(|before| before.stack)
                    {
                        return Err("death selected split receipt mismatch".into());
                    }
                steps.push(P::Stack {
                    item: drop.source,
                    quantity: change.after.stack,
                    value: change
                        .after
                        .stack
                        .checked_mul(change.after.unit_value)
                        .ok_or("death split value overflow")?,
                });
            }
            DeathDropOrigin::Pack | DeathDropOrigin::SlipperyPack => {
                if drop.wielded_location != 0
                    || drop.source != drop.dropped
                    || change
                        .before
                        .as_ref()
                        .is_none_or(|item| item.stack != drop.amount)
                    || change.after.stack != drop.amount
                    || !matches!(change.after.place, bace_inventory::ItemPlace::Contained { container, .. } if container == ticket.corpse)
                {
                    return Err("death selected pack receipt mismatch".into());
                }
                public.push(steps.len());
                steps.push(P::Container {
                    item: drop.source,
                    value: 0,
                });
                steps.push(P::Remove(drop.source));
                steps.push(P::PrivateProperty {
                    property: 5,
                    value: PropertyValue::Int(burden(drop.burden_after)?),
                });
                removed.push(drop.source);
                required_sequences.push(drop.source);
            }
            DeathDropOrigin::Wield | DeathDropOrigin::SlipperyWield => {
                receipt::append_dequip(
                    ticket,
                    drop.source,
                    drop.wielded_location,
                    drop.burden_after,
                    update,
                    set_messages,
                    &mut steps,
                    &mut public,
                )?;
                removed.push(drop.source);
                required_sequences.push(drop.source);
            }
        }
    }
    if let Some(health) = ticket.gear_health {
        // One committed roster yields one final GearMaxHealth. Place the
        // pair before the last dequip deletion and keep later broadcasts
        // aligned if other losses follow that piece.
        let at = steps
            .iter()
            .rposition(|p| matches!(p, P::Delete(_)))
            .ok_or("death gear health without a dequip")?;
        let messages = sets::health_messages(health)?;
        for index in public.iter_mut().filter(|i| **i >= at) {
            *index += messages.len();
        }
        steps.splice(at..at, messages);
    }
    Ok(LossMessages {
        steps,
        public,
        removed,
        required_sequences,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_inventory::{ItemChange, ItemPlace};
    use bace_simulation::{DeathCoinSource, DeathDestroyedReceipt};
    use bace_storage_codec::ItemPlacementV2;

    #[test]
    fn destroy_then_coins_then_slippery_dequips_are_one_ordered_private_and_public_batch() {
        let (mut ticket, _) = super::super::super::corpse_location::tests::fixture(
            false,
            true,
            bace_interactions::PlayerDeathKind::Ordinary,
        );
        let (actor, corpse, mut drop, mut changes, mut rows) = equipped_corpse::tests::fixture();
        drop.origin = DeathDropOrigin::SlipperyWield;
        drop.amount = 4;
        changes[0].after.stack = 4;
        changes[0].after.maximum_stack = 10;
        let prior = changes[0].before.as_mut().unwrap();
        prior.stack = 4;
        prior.maximum_stack = 10;
        let mut saved = ItemSaveV5::decode(&rows[0].bytes).unwrap();
        saved.entity.state.properties.ints = vec![
            bace_content::Property { id: 12, value: 4 },
            bace_content::Property { id: 33, value: -1 },
        ];
        rows[0].bytes = saved.encode().unwrap();

        let destroyed = EntityId(0x8000_0022);
        let mut deleted = changes[0].clone();
        let before = deleted.before.as_mut().unwrap();
        before.id = destroyed;
        before.place = ItemPlace::Contained {
            container: actor,
            slot: 0,
            equipped: 1,
        };
        deleted.after.id = destroyed;
        deleted.after.place = ItemPlace::Removed;
        deleted.after.stack = 0;
        saved.entity.object_id = destroyed.0;
        saved.placement = ItemPlacementV2::Removed;
        saved.entity.state.properties.ints[0].value = 0;
        saved.entity.state.properties.ints[1].value = -2;
        rows.push(bace_persistence::SaveSnapshot {
            object_id: destroyed.0,
            mutation_revision: 2,
            expected_version: 1,
            bytes: saved.encode().unwrap(),
        });
        changes.push(deleted);

        let coin = EntityId(0x8000_0023);
        let mut old = changes[0].before.as_ref().unwrap().clone();
        old.id = coin;
        old.template = 273;
        old.place = ItemPlace::Contained {
            container: actor,
            slot: 0,
            equipped: 0,
        };
        let mut after = old.clone();
        after.place = ItemPlace::Contained {
            container: corpse,
            slot: 0,
            equipped: 0,
        };
        after.revision = 2;
        changes.push(ItemChange {
            before: Some(old),
            after,
        });
        ticket.corpse = corpse;
        ticket.corpse_items = vec![coin, drop.source];
        ticket.inventory.proposal.changes = changes;
        let transcript = DeathInventoryTranscript {
            drops: vec![drop],
            destroyed: vec![DeathDestroyedReceipt {
                item: destroyed,
                burden_after: 9,
            }],
            coin_sources: vec![DeathCoinSource {
                source: coin,
                before: 4,
                after: 4,
                whole: true,
                burden_after: 5,
                coin_value_after: 4,
            }],
            coin_drops: vec![coin],
            coin_amount: 4,
            pyreals_destroyed: false,
        };
        assert_eq!(
            receipt::lost_equipment(&ticket, &transcript, &rows).unwrap(),
            [destroyed, drop.source]
        );
        let update = EquipmentVisibilityUpdate {
            actor,
            operation: ticket.operation,
            before_revision: 1,
            after_revision: 2,
            incarnation: 1,
            instance_sequence: 1,
            model: Default::default(),
            children: vec![],
            descriptions: vec![],
        };
        assert!(prepare(&ticket, &transcript, None, &[]).is_err());
        let batch = prepare(&ticket, &transcript, Some(&update), &[]).unwrap();
        // Nonselectable destroy, whole currency, selectable Slippery.
        assert_eq!(batch.steps.len(), 7 + 4 + 8);
        assert_eq!(batch.public, [0, 7, 11, 12]);
        assert!(matches!(batch.steps[0], P::Appearance { .. }));
        assert!(matches!(batch.steps[7],P::Container{item,..} if item==coin));
        assert!(matches!(batch.steps[11], P::Effect(_)));
        assert!(matches!(batch.steps[12], P::Appearance { .. }));
        assert_eq!(batch.removed, [destroyed, coin, drop.source]);
        // Player_Inventory.cs:401–415, EnchantmentManager.cs:481–493.
        // Set removal is Dispel, before Delete, private to the dead player.
        let wire = bace_wire::Enchantment {
            spell_id: 2579,
            layer: 1,
            category: 1,
            has_spell_set_id: 1,
            power: 20,
            start_time: 0.,
            duration: -1.,
            caster_id: 22,
            degrade_modifier: 0.,
            degrade_limit: 0.,
            last_time_degraded: 0.,
            stat_type: 0x9002,
            stat_key: 1,
            stat_value: 20.,
            spell_set_id: Some(5),
        };
        let messages = [
            (
                destroyed,
                sets::SetMessage::Remove {
                    spell: 2572,
                    layer: 2,
                },
            ),
            (destroyed, sets::SetMessage::Update(wire)),
        ];
        let with_sets = prepare(&ticket, &transcript, Some(&update), &messages).unwrap();
        assert_eq!(with_sets.public, [0, 9, 13, 14]);
        assert!(matches!(&with_sets.steps[4..8], [
            P::Effect(bace_wire::CombatEffect::Sound{sound_id:0x8d,..}),
            P::Magic(bace_wire::MagicEvent::Dispel{spell:2572,layer:2}),
            P::Magic(bace_wire::MagicEvent::UpdateEnchantment(e)),
            P::Delete(id)
        ] if **e == wire && *id == destroyed));
        assert_eq!(batch.required_sequences, [destroyed, coin, drop.source]);
        ticket
            .before_enchantments
            .push(bace_magic::EnchantmentEntry {
                spell: 432,
                caster: drop.source.0,
                school: bace_magic::MagicSchool::Life,
                spec: bace_magic::EnchantmentSpec {
                    category: 1,
                    power: 1,
                    duration: 60.,
                    layer: 2,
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
            });
        let purged = prepare(&ticket, &transcript, Some(&update), &[]).unwrap();
        assert_eq!(purged.steps.len(), batch.steps.len());
        ticket.purge_bad = true;
        let retained = prepare(&ticket, &transcript, Some(&update), &[]).unwrap();
        let dispel = retained
            .steps
            .iter()
            .position(|step| {
                matches!(
                    step,
                    P::Magic(bace_wire::MagicEvent::Dispel {
                        spell: 432,
                        layer: 2
                    })
                )
            })
            .unwrap();
        assert!(matches!(retained.steps[dispel - 1], P::Appearance { .. }));
        assert!(matches!(
            retained.steps[dispel + 1],
            P::Property { property: 3, .. }
        ));
        assert_eq!(retained.public, batch.public);
        ticket.gear_health = Some(0);
        let health = prepare(&ticket, &transcript, Some(&update), &messages).unwrap();
        let at = health
            .steps
            .iter()
            .position(|p| matches!(p, P::PrivateProperty { property: 379, .. }))
            .unwrap();
        assert!(matches!(&health.steps[at..at+3], [
            P::PrivateProperty{property:379,value:PropertyValue::Int(0)},
            P::Vital{vital:2,current:0},
            P::Delete(id)
        ] if *id == drop.source));
        assert_eq!(health.steps.len(), with_sets.steps.len() + 3); // dispel and vital pair
        assert_eq!(health.public, with_sets.public);
        rows[1].expected_version = 0;
        assert!(receipt::lost_equipment(&ticket, &transcript, &rows).is_err());
        rows[1].expected_version = 1;
        saved.entity.state.properties.ints[1].value = 1;
        rows[1].bytes = saved.encode().unwrap();
        assert!(receipt::lost_equipment(&ticket, &transcript, &rows).is_err());
    }

    #[test]
    fn equipped_split_and_shifted_coin_source_never_dequip_or_broadcast() {
        let (mut ticket, _) = super::super::super::corpse_location::tests::fixture(
            false,
            true,
            bace_interactions::PlayerDeathKind::Ordinary,
        );
        let (actor, corpse, mut drop, mut changes, _) = equipped_corpse::tests::fixture();
        drop.origin = DeathDropOrigin::Split;
        drop.dropped = EntityId(0x80000030);
        let mut split = changes[0].after.clone();
        split.id = drop.dropped;
        let before = changes[0].before.as_mut().unwrap();
        before.maximum_stack = 10;
        before.stack = 4;
        let mut after = before.clone();
        after.revision += 1;
        after.stack -= 1;
        changes[0].after = after;
        let coin = EntityId(0x80000031);
        let mut source = changes[0].before.as_ref().unwrap().clone();
        source.id = coin;
        source.template = 273;
        source.place = ItemPlace::Contained {
            container: actor,
            slot: 2,
            equipped: 0,
        };
        let mut remainder = source.clone();
        remainder.stack = 2;
        remainder.revision += 1;
        remainder.place = ItemPlace::Contained {
            container: actor,
            slot: 1,
            equipped: 0,
        };
        changes.push(ItemChange {
            before: None,
            after: split,
        });
        changes.push(ItemChange {
            before: Some(source),
            after: remainder,
        });
        ticket.inventory.proposal.changes = changes;
        ticket.corpse = corpse;
        let tx = DeathInventoryTranscript {
            drops: vec![drop],
            destroyed: vec![],
            coin_sources: vec![DeathCoinSource {
                source: coin,
                before: 4,
                after: 2,
                whole: false,
                burden_after: 6,
                coin_value_after: 2,
            }],
            coin_drops: vec![],
            coin_amount: 2,
            pyreals_destroyed: true,
        };
        let batch = prepare(&ticket, &tx, None, &[]).unwrap();
        assert!(batch.public.is_empty() && batch.removed.is_empty());
        assert!(
            matches!(batch.steps.as_slice(),[P::Stack{quantity:2,..},P::PrivateProperty{property:5,..},P::PrivateProperty{property:20,..},P::Stack{item,quantity:3,..}] if *item==drop.source)
        );
        ticket.inventory.proposal.changes[2].after.place = ItemPlace::Contained {
            container: corpse,
            slot: 1,
            equipped: 0,
        };
        assert!(prepare(&ticket, &tx, None, &[]).is_err());
    }
}

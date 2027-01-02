//! One owner-only batch. Never publish products or acknowledge a pending save.
use super::*;
use bace_crafting::{CraftError, UnsupportedSalvage};
use bace_replication::{InventoryProjection as Step, Sequences};
use bace_simulation::CraftingDecision;
use bace_wire::{CraftingEvent, InventoryEvent, SimpleGameEvent};

impl GameRuntime {
    pub(in crate::game_runtime::crafting) fn project_salvage_output(
        &mut self,
    ) -> Result<(), String> {
        let p = self
            .crafting
            .pending
            .as_ref()
            .ok_or("salvage output lost owner")?;
        let state = p.salvage.as_ref().ok_or("salvage output lost request")?;
        let key = p.key;
        let binding = p.binding;
        let max = self.limits.message_bytes;
        let mut steps = Vec::new();
        let mut created = Vec::new();
        let mut sequences = Vec::new();
        let unsuitable;
        let mut removed = Vec::new();
        let mut failure = None;
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("salvage counters missing")?;
        if let Phase::Failed(error) = &p.phase {
            failure = Some(error.clone());
            let code = match p.rejection {
                Some(CraftError::Busy) => WeenieError::YoureTooBusy,
                Some(CraftError::Capacity) => WeenieError::FullInventoryLocation,
                _ => state.error,
            };
            steps.push(Step::Simple(SimpleGameEvent::WeenieError(code.value())));
        } else {
            let proposal = match (&p.phase, &p.completion) {
                (Phase::SalvageEmpty(proposal), None) => proposal,
                (Phase::Saving, Some(completion)) if completion.committed => {
                    let CraftingDecision::Salvage(proposal) = &completion.work.ticket.decision
                    else {
                        return Err("unexpected non-salvage completion".into());
                    };
                    let assets = state.assets.as_ref().ok_or("salvage assets missing")?;
                    let character = self
                        .character_assets
                        .as_ref()
                        .ok_or("salvage CharGen missing")?;
                    if completion.work.generated.len() != proposal.bags.len()
                        || proposal.operation_id != p.operation
                        || proposal.tool.id != p.source
                    {
                        return Err("unexpected salvage receipt".into());
                    }
                    for (id, _) in &proposal.consumed {
                        removed.push(EntityId(*id));
                        steps.push(Step::Remove(EntityId(*id)));
                    }
                    for (product, bag) in completion.work.generated.iter().zip(&proposal.bags) {
                        let id = EntityId(product.object_id);
                        let saved = self
                            .online_saves
                            .inventory_baseline(binding.actor.0, id.0)
                            .ok_or("committed salvage bag missing")?;
                        if replica.item_properties.contains_key(&id)
                            || saved.entity.state.weenie_id != bag.template
                        {
                            return Err("salvage bag identity collision".into());
                        }
                        let bace_storage_codec::ItemPlacementV2::Contained {
                            container,
                            slot,
                            equipped: 0,
                            pack_slot: false,
                        } = saved.placement
                        else {
                            return Err("committed salvage bag placement".into());
                        };
                        if container != binding.actor.0 {
                            return Err("committed salvage bag owner".into());
                        }
                        let seq =
                            Sequences::new(256).map_err(|e| format!("salvage sequences: {e:?}"))?;
                        let object = crate::player_entry::prepare_entry_object(
                            id.0,
                            &saved.entity.state,
                            crate::player_entry::prepare_item_model(
                                &saved.entity.state,
                                &assets.appearance.borrowed(character.char_gen()),
                            )?,
                            crate::game_runtime::inventory::output::committed_state(saved, &seq)?,
                        )?;
                        created.push((
                            object,
                            InventoryEvent::PutInContainer {
                                object_id: id.0,
                                container_id: container,
                                placement: i32::try_from(slot).map_err(|_| "salvage bag slot")?,
                                container_type: 0,
                            },
                        ));
                        sequences.push((id, seq));
                    }
                    for (object, event) in &created {
                        steps.push(Step::Create(object));
                        steps.push(Step::Event(event.clone()));
                    }
                    steps.push(Step::PrivateProperty {
                        property: 5,
                        value: bace_wire::PropertyValue::Int(
                            i32::try_from(completion.work.ticket.inventory.actor_burden)
                                .map_err(|_| "salvage burden overflow")?,
                        ),
                    });
                    proposal
                }
                (Phase::Saving, Some(_)) => {
                    self.crafting
                        .pending
                        .as_mut()
                        .expect("pending salvage")
                        .phase = Phase::Failed("salvage persistence rejected".into());
                    return Ok(());
                }
                _ => return Ok(()),
            };
            let (invalid, bags) = crate::crafting_output::salvage_results(binding, proposal)
                .map_err(|e| format!("salvage result: {e:?}"))?;
            unsuitable = invalid;
            if proposal
                .unsuitable
                .iter()
                .any(|(_, why)| *why == UnsupportedSalvage::InTrade)
            {
                steps.push(Step::Simple(SimpleGameEvent::WeenieError(
                    WeenieError::YouCannotSalvageItemsInTrading.value(),
                )));
            }
            for index in 0..bags.len().max(1) {
                steps.push(Step::Crafting(CraftingEvent::SalvageResult {
                    skill: proposal.reporting_skill,
                    unsuitable: if index == 0 { &unsuitable } else { &[] },
                    result: bags.get(index).copied(),
                    augmentation_bonus: proposal.augmentation_bonus,
                }));
            }
        }
        let batch = replica
            .events
            .project_inventory_with_actor(
                binding,
                &steps,
                &mut replica.item_properties,
                Some(&mut replica.properties),
                output::objects(max),
                output::limits(max),
            )
            .map_err(|e| format!("salvage projection: {e:?}"))?;
        for id in removed {
            replica.item_properties.remove(&id);
        }
        replica.item_properties.extend(sequences);
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        if let Some(error) = failure {
            self.crafting.failures.insert(key, error);
        } else {
            self.crafting.failures.remove(&key);
        }
        self.crafting.finish_pending();
        Ok(())
    }
}

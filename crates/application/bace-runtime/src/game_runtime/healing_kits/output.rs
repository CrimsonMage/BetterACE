use super::*;
use bace_inventory::ItemPlace;
use bace_replication::InventoryProjection as P;
use bace_wire::{PropertyValue, SimpleGameEvent};

impl GameRuntime {
    pub(super) fn project_healing_kit_output(&mut self) -> Result<(), String> {
        if !self.publish_unlock()? {
            return Ok(());
        }
        let Some(p) = self.healing_kits.pending.as_ref() else {
            return Ok(());
        };
        if matches!(p.phase, Phase::Finished) && p.patient.is_some() && !p.patient_delivered {
            return self.project_healing_patient();
        }
        let key = p.key;
        if self
            .sessions
            .get(&key)
            .is_none_or(|session| session.disconnected || session.terminated)
        {
            if matches!(
                p.phase,
                Phase::Rejected(_)
                    | Phase::Finished
                    | Phase::Signaled(_)
                    | Phase::CraftToolSound(_)
            ) {
                self.healing_kits.pending = None;
            }
            return Ok(());
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(());
        }
        let binding = CharacterBinding {
            actor: p.context.actor,
            account: p.context.account,
            session: p.context.session,
        };
        let terminal = matches!(
            p.phase,
            Phase::Rejected(_) | Phase::Finished | Phase::Signaled(_) | Phase::CraftToolSound(_)
        );
        let ready = p.return_style.filter(|_| terminal).map(|style| (style, 3));
        if let Some((style, command)) = p.motion.or(ready) {
            if !self.observer_room(1, 4096) {
                return Ok(());
            }
            let replica = self
                .players
                .replication(binding.actor)
                .ok_or("healing motion counters missing")?;
            let mut messages = Vec::new();
            if command == 0x4000_001c && p.scroll.as_ref().is_some_and(|s| s.stance.is_some()) {
                let max = self.limits.message_bytes;
                let batch = replica
                    .events
                    .project_inventory_with_actor(
                        binding,
                        &[P::PrivateProperty {
                            property: 40,
                            value: PropertyValue::Int(1),
                        }],
                        &mut replica.item_properties,
                        Some(&mut replica.properties),
                        objects(max),
                        limits(max),
                    )
                    .map_err(|e| format!("scroll stance projection: {e:?}"))?;
                messages.extend(batch.messages.into_iter().map(|m| (m.queue, m.bytes)));
            }
            let view = bace_wire::MovementDescription {
                autonomous: false,
                motion_flags: 0,
                current_style: style as u16,
                body: bace_wire::MotionBody::State {
                    state: bace_wire::InterpretedMotion {
                        current_style: Some(style as u16),
                        forward_command: Some(if p.food.is_some() { command as u16 } else { 3 }),
                        commands: if p.food.is_some() {
                            Vec::new()
                        } else {
                            vec![bace_wire::MotionCommandItem {
                                raw_command: command as u16,
                                sequence: 0,
                                autonomous: false,
                                speed: 1.0,
                            }]
                        },
                        ..Default::default()
                    },
                    sticky_object: None,
                },
            };
            let motion = bace_replication::project_server_motion(
                binding.actor.0,
                &view,
                &mut replica.properties,
                limits(self.limits.message_bytes),
            )
            .map_err(|error| format!("healing motion projection: {error:?}"))?;
            messages.push((motion.queue, motion.bytes.clone()));
            self.network_output
                .push_back(NetworkCommand::SendOrderedBatch { key, messages });
            self.retain_observer_messages(vec![(binding.actor, vec![motion])])?;
            let pending = self
                .healing_kits
                .pending
                .as_mut()
                .expect("retained healing motion");
            // Eat/Drink/Reading are forward substate motions. Explicitly return to Ready
            // after the server completes or interrupts the action.
            pending.motion = None;
            pending.return_style = (pending.food.is_some() && command != 3).then_some(style);
            return Ok(());
        }
        if !terminal || !self.observer_room(6, 64 * 1024) {
            return Ok(());
        }
        let mut food_output = super::food_magic::Output::default();
        let mut effect_index = None;
        let mut proficiency = None;
        let mut use_done = false;
        let mut text = String::new();
        let scroll_text;
        let contract_text;
        let mut steps = Vec::new();
        let mut created = None;
        let reward_description;
        match p.phase {
            Phase::Finished if p.reward.is_some() => {
                let reward = p.reward.as_ref().ok_or("redemption output missing")?;
                let completion = p.completion.as_ref().ok_or("redemption receipt missing")?;
                if completion.committed {
                    let ticket = &completion.ticket;
                    let (object, container) = reward.placed(ticket)?;
                    reward_description = object;
                    if let Some(message) = reward.message.as_deref() {
                        steps.push(P::System {
                            text: message,
                            chat_type: 0,
                        });
                    }
                    let create = reward.kind == bace_simulation::ItemRewardKind::UseCreateItem;
                    if !create {
                        steps.push(P::Remove(p.item));
                    }
                    steps.push(P::Create(&reward_description));
                    steps.push(P::Event(bace_wire::InventoryEvent::PutInContainer {
                        object_id: reward.item.id.0,
                        container_id: container.0,
                        placement: 0,
                        container_type: if reward.item.pack_slot { 2 } else { 0 },
                    }));
                    if create {
                        append_stack_change(&mut steps, ticket, p.item)?;
                    } else {
                        let burden = ticket
                            .inventory
                            .as_ref()
                            .ok_or("reward proposal missing")?
                            .proposal
                            .actor_burden;
                        steps.push(P::PrivateProperty {
                            property: 5,
                            value: PropertyValue::Int(
                                i32::try_from(burden).map_err(|_| "reward burden overflow")?,
                            ),
                        });
                    }
                    created = Some(reward.item.id);
                    use_done = true;
                } else {
                    steps.push(P::Simple(SimpleGameEvent::UseDone(0x0036)));
                }
            }
            Phase::Finished | Phase::Rejected(_) if p.pet_give.is_some() => {
                if let Some(completion) = p.completion.as_ref().filter(|c| c.committed) {
                    let ticket = &completion.ticket;
                    append_stack_change(&mut steps, ticket, p.item)?;
                    text = format!("You give {} {}.", p.target_name, p.name);
                    steps.push(P::System {
                        text: &text,
                        chat_type: 0,
                    });
                    effect_index = Some(steps.len());
                    steps.push(P::Effect(bace_wire::CombatEffect::Sound {
                        object_id: p.target.0,
                        sound_id: 0x8e,
                        volume: 1.,
                    }));
                    steps.push(P::System {
                        text: p.pet_give.as_deref().ok_or("pet Give message missing")?,
                        chat_type: 0,
                    });
                    food_output.append(ticket, &mut steps)?;
                } else {
                    steps.push(P::Event(bace_wire::InventoryEvent::SaveFailed {
                        item_id: p.item.0,
                        error: if matches!(
                            p.phase,
                            Phase::Rejected(bace_simulation::HealingKitError::MotionDisrupted)
                        ) {
                            bace_wire::WeenieError::ActionCancelled as u32
                        } else {
                            0
                        },
                    }));
                    if matches!(
                        p.phase,
                        Phase::Rejected(bace_simulation::HealingKitError::Cowers)
                    ) {
                        steps.push(P::Group(bace_wire::GroupEvent::ErrorWithString {
                            code: bace_wire::WeenieErrorWithString::CowersFromYou as u32,
                            text: &p.target_name,
                        }));
                    }
                }
            }
            Phase::CraftToolSound(sound_id) => {
                // EmoteManager.Sound broadcasts through the carrier. The
                // packet still identifies the item itself as the emitter.
                effect_index = Some(steps.len());
                steps.push(P::Effect(bace_wire::CombatEffect::Sound {
                    object_id: p.item.0,
                    sound_id,
                    volume: 1.,
                }));
                steps.push(P::Simple(SimpleGameEvent::UseDone(0)));
            }
            Phase::Signaled(ref announcement) => {
                if let Some(message) = announcement {
                    steps.push(P::System {
                        text: message,
                        chat_type: 0,
                    });
                }
                steps.push(P::Simple(SimpleGameEvent::UseDone(0)));
            }
            Phase::Rejected(error) => {
                let code = match error {
                    bace_simulation::HealingKitError::Key(code) => code as u32,
                    bace_simulation::HealingKitError::NotTrained => 0x04fc,
                    bace_simulation::HealingKitError::FullVital => 0,
                    bace_simulation::HealingKitError::RewardBurden => {
                        steps.push(P::Social(bace_wire::SocialEvent::Transient(
                            "You are too encumbered to use that!",
                        )));
                        0
                    }
                    bace_simulation::HealingKitError::RewardPackFull => {
                        steps.push(P::Social(bace_wire::SocialEvent::Transient(
                            "You do not have enough pack space to use that!",
                        )));
                        0
                    }
                    bace_simulation::HealingKitError::RewardContainerSlotsFull => {
                        steps.push(P::Social(bace_wire::SocialEvent::Transient(
                            "You do not have enough container slots to use that!",
                        )));
                        0
                    }
                    bace_simulation::HealingKitError::ContractListFull(id) => {
                        let name = self
                            .assets
                            .contract_catalog
                            .name(id)
                            .ok_or("missing DAT contract name")?;
                        contract_text = format!(
                            "You currently have the maximum amount of contracts for this character and cannot take on another! You must abandon at least one contract before you can accept the contract for {name}."
                        );
                        steps.push(P::System {
                            text: &contract_text,
                            chat_type: 0,
                        });
                        0
                    }
                    bace_simulation::HealingKitError::DifferentPk => {
                        steps.push(P::Group(bace_wire::GroupEvent::ErrorWithString {
                            code: 0x0053,
                            text: &p.target_name,
                        }));
                        0
                    }
                    bace_simulation::HealingKitError::Cooldown => {
                        steps.push(P::Social(bace_wire::SocialEvent::Transient(
                            "You have used this item too recently",
                        )));
                        0
                    }
                    bace_simulation::HealingKitError::Busy => 0x001d,
                    bace_simulation::HealingKitError::RecentPk => 0x04cc,
                    bace_simulation::HealingKitError::Airborne => 0x04eb,
                    bace_simulation::HealingKitError::UnsupportedTarget => 0x04fe,
                    _ => 0x0036,
                };
                let code = if let Some(message) = p
                    .scroll
                    .as_deref()
                    .and_then(|s| scroll::rejection(s, error))
                {
                    scroll_text = message;
                    steps.push(P::System {
                        text: &scroll_text,
                        chat_type: 0,
                    });
                    0
                } else {
                    code
                };
                if matches!(error, bace_simulation::HealingKitError::FullVital) {
                    match p.vital {
                        Some(bace_entity::EntityVital::Health) => {
                            steps.push(P::Group(bace_wire::GroupEvent::ErrorWithString {
                                code: 0x04ff,
                                text: &p.target_name,
                            }))
                        }
                        Some(bace_entity::EntityVital::Stamina) => {
                            text = format!("{} is already at full stamina!", p.target_name);
                            steps.push(P::Social(bace_wire::SocialEvent::Transient(&text)));
                        }
                        Some(bace_entity::EntityVital::Mana) => {
                            text = format!("{} is already at full mana!", p.target_name);
                            steps.push(P::Social(bace_wire::SocialEvent::Transient(&text)));
                        }
                        None => return Err("healing full-vital result without source vital".into()),
                    }
                }
                if matches!(error, bace_simulation::HealingKitError::MotionDisrupted)
                    && p.weenie_type == 28
                {
                    steps.push(P::System {
                        text: "Your movement disrupted healing!",
                        chat_type: 0,
                    });
                }
                steps.push(P::Simple(SimpleGameEvent::UseDone(code)));
            }
            Phase::Finished => {
                let completion = p.completion.as_ref().ok_or("healing completion missing")?;
                if !completion.committed {
                    steps.push(P::Simple(SimpleGameEvent::UseDone(0x0036)));
                } else {
                    let ticket = &completion.ticket;
                    use_done = true;
                    if let Some(contract) = &ticket.contract {
                        food_output.append(ticket, &mut steps)?;
                        let (saved, _, _) = self
                            .online_saves
                            .baseline(binding.actor.0)
                            .ok_or("contract actor unavailable")?;
                        let now =
                            crate::game_runtime::contracts::now(self.clock, self.last_elapsed)?;
                        use crate::game_runtime::contracts::Update;
                        let update = if contract.membership.before != contract.membership.after {
                            Some(Update::Membership {
                                id: contract.profile.contract,
                                delete: false,
                                display: false,
                            })
                        } else {
                            contract
                                .stamp
                                .as_ref()
                                .map(|stamp| Update::Quest(stamp.name.clone()))
                        };
                        if let Some(update) = update {
                            let events =
                                self.assets.contract_catalog.updates(saved, &update, now)?;
                            steps.extend(events.into_iter().map(P::Contract));
                        }
                        if contract.stamp.is_none() {
                            contract_text = format!(
                                "{} accepted. Click on the quill icon in the lower right corner to open your contract tab to view your active contracts.",
                                p.name
                            );
                            steps.push(P::System {
                                text: &contract_text,
                                chat_type: 0,
                            });
                        }
                        append_stack_change(&mut steps, ticket, p.item)?;
                    } else if let Some((sound, boost)) = p.food {
                        append_vitals(&mut steps, ticket, binding.actor);
                        if let Some(vital) = p.vital {
                            let verb = if boost < 0 { "takes" } else { "restores" };
                            text = format!(
                                "The {} {verb} {} points of your {}.",
                                p.name,
                                ticket.heal_amount,
                                vital_name(vital)
                            );
                            steps.push(P::System {
                                text: &text,
                                chat_type: 0,
                            });
                        }
                        if p.scroll.is_none() {
                            food_output.append(ticket, &mut steps)?;
                            effect_index = Some(steps.len());
                            steps.push(P::Effect(bace_wire::CombatEffect::Sound {
                                object_id: binding.actor.0,
                                sound_id: sound,
                                volume: 1.,
                            }));
                        }
                        append_stack_change(&mut steps, ticket, p.item)?;
                        if let Some(scroll) = &p.scroll {
                            if ticket.learned_spell != Some(scroll.spell) {
                                return Err("committed scroll spell mismatch".into());
                            }
                            steps.push(P::Magic(bace_wire::MagicEvent::UpdateSpell {
                                spell: scroll.spell,
                                layer: 0,
                            }));
                            effect_index = Some(steps.len());
                            steps.push(P::Effect(bace_wire::CombatEffect::Script {
                                object_id: binding.actor.0,
                                script_id: 0x1c,
                                speed: 1.,
                            }));
                            scroll_text = format!("You learn the {} spell.\n", scroll.name);
                            steps.push(P::System {
                                text: &scroll_text,
                                chat_type: 0,
                            });
                            steps.push(P::System {
                                text: "The scroll is destroyed.",
                                chat_type: 0,
                            });
                        }
                    } else {
                        if let Some(inventory) = &ticket.inventory {
                            let item = inventory
                                .proposal
                                .changes
                                .iter()
                                .find(|c| c.after.id == p.item)
                                .ok_or("healing kit charge missing")?;
                            let remaining = item
                                .after
                                .structure
                                .ok_or("healing kit charge Structure missing")?;
                            steps.push(P::Property {
                                item: p.item,
                                property: 92,
                                value: PropertyValue::Int(
                                    i32::try_from(remaining)
                                        .map_err(|_| "healing Structure overflow")?,
                                ),
                            });
                            if !matches!(item.after.place, ItemPlace::Removed) {
                                steps.push(P::Property {
                                    item: p.item,
                                    property: 19,
                                    value: PropertyValue::Int(
                                        i32::try_from(item.after.unit_value)
                                            .map_err(|_| "healing Value overflow")?,
                                    ),
                                });
                            }
                            let name = if ticket.unlock.is_some() {
                                "key"
                            } else {
                                &p.name
                            };
                            text = if p.weenie_type == 23 {
                                if remaining == 0 {
                                    "Your lockpicks are used up.".to_string()
                                } else {
                                    format!(
                                        "Your lockpicks have {remaining} use{} left.",
                                        if remaining == 1 { "" } else { "s" }
                                    )
                                }
                            } else if remaining == 0 {
                                format!(" Your {name} is used up.")
                            } else {
                                format!(
                                    " Your {} has {remaining} use{} left.",
                                    name,
                                    if remaining == 1 { "" } else { "s" }
                                )
                            };
                            if matches!(item.after.place, ItemPlace::Removed) {
                                append_consumption(
                                    &mut steps,
                                    P::Remove(p.item),
                                    inventory.proposal.actor_burden,
                                )?;
                            }
                        }
                        let subject = if p.patient.is_some() {
                            p.target_name.as_str()
                        } else {
                            "yourself"
                        };
                        if p.weenie_type == 23 {
                            append_vitals(&mut steps, ticket, binding.actor);
                            text = if ticket.success {
                                format!(
                                    "You have successfully picked the lock!  It is now unlocked.\n {text}"
                                )
                            } else {
                                format!(
                                    "You have failed to pick the lock.  It is still locked.  {text}"
                                )
                            };
                        } else if ticket.unlock.is_some() {
                            text = format!(
                                "The {} has been unlocked.\n{}",
                                p.target_name,
                                text.trim_start()
                            );
                        } else if ticket.success {
                            append_vitals(&mut steps, ticket, binding.actor);
                            let target_vital = vital_name(p.vital.ok_or("missing healing vital")?);
                            text = format!(
                                "You {}heal {subject} for {} {} points.{}",
                                if ticket.critical { "expertly " } else { "" },
                                ticket.heal_amount,
                                target_vital,
                                text
                            );
                        } else {
                            text = format!("You fail to heal {subject}.{text}");
                        }
                        steps.push(P::System {
                            text: &text,
                            chat_type: 0,
                        });
                        proficiency = ticket.proficiency.as_ref().map(|p| {
                            bace_replication::CraftingProficiencyProjection {
                                skill: (p.change.spent > 0).then(|| {
                                    bace_replication::CraftingSkillSpend {
                                        after: p.change.after,
                                        available: p.change.earned.experience.before_available
                                            - u64::from(p.change.spent),
                                        rank_changed: p.change.before.ranks != p.change.after.ranks,
                                        base: p.skill_base,
                                        maximum: p.skill_maximum,
                                    }
                                }),
                                experience: p.experience.as_ref(),
                            }
                        });
                    }
                }
            }
            _ => return Ok(()),
        }
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("healing canonical counters missing")?;
        if replica.key != key || replica.binding != binding {
            return Err("healing output binding mismatch".into());
        }
        let max = self.limits.message_bytes;
        let fresh = created
            .map(|id| {
                if replica.item_properties.contains_key(&id)
                    || !replica.item_properties.contains_key(&p.item)
                {
                    return Err("reward output sequence identity".to_string());
                }
                bace_replication::Sequences::new(256)
                    .map(|seq| (id, seq))
                    .map_err(|e| format!("reward sequences: {e:?}"))
            })
            .transpose()?;
        let mut batch = bace_replication::project_crafting_commit(
            &mut replica.events,
            binding,
            &steps,
            &mut replica.item_properties,
            &mut replica.properties,
            proficiency,
            use_done,
            objects(max),
            limits(max),
        )
        .map_err(|e| format!("healing output projection: {e:?}"))?;
        if let Some((id, sequences)) = fresh {
            if steps
                .iter()
                .any(|step| matches!(step, P::Remove(old) if *old == p.item))
            {
                replica.item_properties.remove(&p.item);
            }
            replica.item_properties.insert(id, sequences);
        }
        if let Some(i) = effect_index {
            batch.observers.push(
                batch
                    .owner
                    .messages
                    .get(i)
                    .ok_or("missing consumable visual or sound")?
                    .clone(),
            );
        }
        let observers = batch.observers;
        let batch = batch.owner;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        if !observers.is_empty() {
            self.retain_observer_messages(vec![(binding.actor, observers)])?;
        }
        self.healing_kits.pending = None;
        Ok(())
    }
}

fn objects(max: usize) -> bace_wire::ObjectCodecLimits {
    bace_wire::ObjectCodecLimits {
        max_string_bytes: 4096,
        max_model_entries: 4096,
        max_children: 1024,
        max_restrictions: 1024,
        max_motion_commands: 1024,
        max_message_bytes: max,
    }
}
fn limits(max: usize) -> bace_replication::BatchLimits {
    bace_replication::BatchLimits {
        max_messages: 4096,
        max_message_bytes: max,
        max_bytes: 64 * 1024 * 1024,
        max_string_bytes: 4096,
    }
}

fn vital_name(vital: bace_entity::EntityVital) -> &'static str {
    match vital {
        bace_entity::EntityVital::Health => "Health",
        bace_entity::EntityVital::Stamina => "Stamina",
        bace_entity::EntityVital::Mana => "Mana",
    }
}
// Pinned ACE Player_Inventory.TryConsumeFromInventoryWithNetworking
// reports the new carried burden after the stack change or final removal.
fn append_stack_change(
    steps: &mut Vec<P<'_>>,
    ticket: &HealingKitTicket,
    item_id: EntityId,
) -> Result<(), String> {
    if let Some(inventory) = &ticket.inventory {
        let item = &inventory
            .proposal
            .changes
            .iter()
            .find(|c| c.after.id == item_id)
            .ok_or("consumable stack missing")?
            .after;
        let change = if matches!(item.place, ItemPlace::Removed) {
            P::Remove(item_id)
        } else {
            P::Stack {
                item: item_id,
                quantity: item.stack,
                value: item
                    .unit_value
                    .checked_mul(item.stack)
                    .ok_or("food value overflow")?,
            }
        };
        append_consumption(steps, change, inventory.proposal.actor_burden)?;
    }
    Ok(())
}

fn append_consumption<'a>(
    steps: &mut Vec<P<'a>>,
    change: P<'a>,
    burden: u64,
) -> Result<(), String> {
    let burden = i32::try_from(burden).map_err(|_| "consumable burden overflow")?;
    steps.push(change);
    steps.push(P::PrivateProperty {
        property: 5,
        value: PropertyValue::Int(burden),
    });
    Ok(())
}

fn append_vitals(steps: &mut Vec<P<'_>>, ticket: &HealingKitTicket, actor: EntityId) {
    for mutation in ticket.vitals.iter().filter(|m| m.actor == actor) {
        let vital = match mutation.vital {
            bace_entity::EntityVital::Health => 2,
            bace_entity::EntityVital::Stamina => 4,
            bace_entity::EntityVital::Mana => 6,
        };
        steps.push(P::Vital {
            vital,
            current: mutation.after,
        });
    }
}

impl GameRuntime {
    // The patient's private receipt has its own sequence owner. Retain delivery
    // independently so a blocked healer cannot duplicate these messages.
    fn project_healing_patient(&mut self) -> Result<(), String> {
        let p = self
            .healing_kits
            .pending
            .as_mut()
            .ok_or("healing output missing")?;
        let (key, binding) = p.patient.ok_or("healing target missing")?;
        let completed = p.completion.as_ref().ok_or("healing completion missing")?;
        if !completed.committed
            || self
                .sessions
                .get(&key)
                .is_none_or(|s| s.disconnected || s.terminated)
        {
            p.patient_delivered = true;
            return Ok(());
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(());
        }
        let ticket = &completed.ticket;
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("patient replication missing")?;
        if replica.key != key
            || replica.binding != binding
            || ticket.patient.map(|(b, _)| b) != Some(binding)
        {
            return Err("healing patient binding mismatch".into());
        }
        let mut steps = Vec::new();
        append_vitals(&mut steps, ticket, binding.actor);
        let text = if ticket.success {
            format!(
                "{} heals you for {} {} points.",
                p.healer_name,
                ticket.heal_amount,
                vital_name(p.vital.ok_or("healing vital missing")?)
            )
        } else {
            format!("{} fails to heal you.", p.healer_name)
        };
        steps.push(P::System {
            text: &text,
            chat_type: 0,
        });
        let max = self.limits.message_bytes;
        let batch = replica
            .events
            .project_inventory_with_actor(
                binding,
                &steps,
                &mut replica.item_properties,
                Some(&mut replica.properties),
                objects(max),
                limits(max),
            )
            .map_err(|e| format!("healing patient projection: {e:?}"))?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        p.patient_delivered = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_charge_removes_the_kit_then_corrects_the_owners_burden() {
        let mut steps = vec![];
        append_consumption(&mut steps, P::Remove(EntityId(42)), 81).unwrap();
        assert!(matches!(
            steps.as_slice(),
            [
                P::Remove(EntityId(42)),
                P::PrivateProperty {
                    property: 5,
                    value: PropertyValue::Int(81)
                }
            ]
        ));
        steps.clear();
        assert!(append_consumption(&mut steps, P::Remove(EntityId(42)), u64::MAX).is_err());
        assert!(steps.is_empty());
    }
}

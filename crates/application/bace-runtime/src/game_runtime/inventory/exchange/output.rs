//! Per-session ordered batches, including trade-only descriptions. Previews
//! never enter a character's private inventory counter set before settlement.
use super::super::output::{batch_limits, committed_state, object_limits};
use super::*;
use bace_replication::{InventoryProjection as P, Sequences};
use bace_wire::{InventoryEvent as Event, PropertyValue, SimpleGameEvent::WeenieError};

pub(super) fn sequences() -> Result<Sequences, String> {
    Sequences::new(256).map_err(|e| format!("exchange object sequences: {e:?}"))
}
impl GameRuntime {
    pub(super) fn project_exchange(&mut self, w: &mut Work, n: N) -> Result<bool, String> {
        if n == N::Unchanged {
            return Ok(true);
        }
        while w.sent < 2 {
            let i = w.sent;
            if self.endpoint_online(w.pair, i)
                && !(i == 1 && matches!(n, N::Refused(_) | N::Olthoi(_)))
            {
                if self.network_output.len() >= self.limits.messages {
                    return Ok(false);
                }
                if n == N::Committed && w.gear.is_some() && !self.observer_room(1, 1024 * 1024) {
                    return Ok(false);
                }
                if !self.exchange_batch(w, n, i)? {
                    return Ok(false);
                }
            }
            w.sent += 1;
        }
        let windows = &mut self.inventory.exchange.windows;
        match n {
            N::Opened => windows.push_back(Window {
                pair: w.pair,
                check: Instant::now() + Duration::from_millis(500),
                previews: BTreeMap::new(),
            }),
            N::Closed | N::EnteredCombat => {
                windows.retain(|window| !window.pair.keys.contains(&w.pair.keys[0]))
            }
            N::Added(item) => {
                if let Some(window) = windows
                    .iter_mut()
                    .find(|window| window.pair.keys.contains(&w.pair.keys[0]))
                {
                    window.previews.insert(item, w.pair.keys[1]);
                }
            }
            N::Reset
            | N::Committed
            | N::RolledBack
            | N::Busy(_)
            | N::Overburdened(_)
            | N::NoSlots(_)
                if !matches!(w.action, A::Give { .. }) =>
            {
                if let Some(window) = windows
                    .iter_mut()
                    .find(|window| window.pair.keys.contains(&w.pair.keys[0]))
                {
                    window.previews.clear();
                }
            }
            _ => {}
        }
        Ok(true)
    }
    fn exchange_batch(&mut self, w: &Work, n: N, i: usize) -> Result<bool, String> {
        let key = w.pair.keys[i];
        let binding = w.pair.parties[i];
        let who = w.pair.ids()[0];
        let me = binding.actor;
        let mut additions = Vec::new();
        let mut deletions = Vec::new();
        let mut steps = Vec::new();
        let mut public = Vec::new();
        let mut motion = None;
        let max = self.limits.message_bytes;
        let mut limits = batch_limits(max);
        let mut broadcasts = Vec::new();
        let gear_messages;
        let visibility;
        let created;
        let chat;
        if let Some(text) = w.refusal_text {
            steps.push(P::Social(bace_wire::SocialEvent::Transient(text)));
        }
        // ACE Player_Trade.cs:196–231 sends both participants the
        // accepting character and perspective-specific text. The second
        // acceptance shares the terminal batch so blocked output cannot
        // publish completion before the durable receipt.
        let accepted;
        if matches!(w.action, A::Accept)
            && matches!(
                n,
                N::Accepted | N::Committed | N::Busy(_) | N::Overburdened(_) | N::NoSlots(_)
            )
        {
            steps.push(P::Event(Event::AcceptTrade { who }));
            let text = if i == 0 {
                "You have accepted the offer"
            } else {
                let name = &self
                    .online_saves
                    .baseline(who)
                    .ok_or("missing accepting player")?
                    .0
                    .player
                    .name;
                accepted = format!("{name} has accepted the offer");
                &accepted
            };
            steps.push(P::Social(bace_wire::SocialEvent::Transient(text)));
            if n == N::Committed {
                steps.push(P::Social(bace_wire::SocialEvent::Transient(
                    "The items are being traded",
                )));
            }
        }
        match n {
            N::Opened => steps.push(P::Event(Event::RegisterTrade {
                initiator_id: who,
                partner_id: w.pair.ids()[1 - i],
            })),
            N::Added(item) => {
                steps.push(P::Event(Event::ClearTradeAcceptance));
                if i == 1 {
                    created = self.exchange_description(w, who, item)?;
                    steps.push(P::Create(&created));
                }
                steps.push(P::Event(Event::AddToTrade {
                    object_id: item.0,
                    side: i as u32 + 1,
                }));
            }
            N::Accepted => {}
            N::Olthoi(_) if matches!(w.action, A::Give { .. }) => {
                // ACE Player_Inventory.cs:3281–3285, sender only.
                let A::Give { item, .. } = w.action else {
                    unreachable!()
                };
                steps.push(P::Social(bace_wire::SocialEvent::Transient(
                    "Olthoi cannot trade items with other players!",
                )));
                steps.push(P::Event(Event::SaveFailed {
                    item_id: item.0,
                    error: 0,
                }));
            }
            N::Olthoi(id) => {
                // Player_Trade.cs:32–45, initiator only.
                steps.push(if id == me {
                    P::System { text: "As a mindless engine of destruction an Olthoi cannot participate in trade negotiations!", chat_type: bace_wire::ChatMessageType::Magic as u32 }
                } else {
                    P::System { text: "The Olthoi's hunger for destruction is too great to understand a request for trade negotiations!", chat_type: bace_wire::ChatMessageType::Broadcast as u32 }
                });
            }
            N::Declined => {
                steps.push(P::Event(Event::DeclineTrade { who }));
                steps.push(P::Social(bace_wire::SocialEvent::Transient(
                    "Trade confirmation failed...",
                )));
            }
            N::Closed
            | N::EnteredCombat
            | N::Reset
            | N::RolledBack
            | N::Busy(_)
            | N::Overburdened(_)
            | N::NoSlots(_) => {
                if let A::Give { item, .. } = w.action {
                    if i == 1 {
                        return Ok(true);
                    }
                    steps.push(P::Event(Event::SaveFailed {
                        item_id: item.0,
                        error: 0,
                    }));
                } else {
                    if let Some(text) = trade_failure_text(n, me) {
                        steps.push(P::Social(bace_wire::SocialEvent::Transient(text)));
                        steps.push(P::Event(Event::ClearTradeAcceptance));
                    } else if matches!(n, N::Closed | N::EnteredCombat) {
                        let reason = if n == N::EnteredCombat {
                            steps.push(P::Simple(WeenieError(0x455)));
                            2
                        } else {
                            1
                        };
                        steps.push(P::Event(Event::CloseTrade { reason }));
                        steps.push(P::Simple(WeenieError(0x451)));
                    } else {
                        if n == N::RolledBack {
                            steps.push(P::Simple(WeenieError(0x456)))
                        }
                        steps.push(P::Event(Event::ResetTrade { who }));
                    }
                    if let Some(window) = self
                        .inventory
                        .exchange
                        .windows
                        .iter()
                        .find(|v| v.pair.keys.contains(&key))
                    {
                        for (&id, &viewer) in &window.previews {
                            // A visible child remains tracked on trade reset.
                            if viewer == key && !self.online_saves.inventory_baseline(w.pair.ids()[1-i],id.0).is_some_and(|row|
                                matches!(row.placement,bace_storage_codec::ItemPlacementV2::Contained{equipped,..} if equipped & 0x0370_0000 != 0)) {
                                additions.push(id);
                                steps.push(P::Delete(id));
                                deletions.push(id);
                            }
                        }
                    }
                }
            }
            N::Refused(reason) => match w.action {
                A::Give { item, .. } => steps.push(P::Event(Event::SaveFailed {
                    item_id: item.0,
                    error: reason,
                })),
                A::Add(item) => steps.push(P::Event(Event::TradeFailure {
                    object_id: item.0,
                    reason,
                })),
                _ => steps.push(P::Simple(WeenieError(reason))),
            },
            N::Committed => {
                let s = w.settlement.as_ref().ok_or("missing exchange completion")?;
                let gift = matches!(w.action, A::Give { .. });
                // Player_Inventory.cs:396–450, Creature_Equipment.cs:430–459.
                // A partial gift has no Unwield transition. Replace its retained
                // child description without publishing a removal.
                let mut unwielded = std::collections::BTreeSet::new();
                if let Some(gear) = w.gear.as_ref()
                    && let Some(wearer) = gear
                        .wearers
                        .iter()
                        .find(|p| p.snapshot.binding() == binding)
                {
                    let op = &wearer
                        .work
                        .as_ref()
                        .ok_or("missing accepted exchange equipment")?
                        .operation;
                    visibility = self.equipment_visibility_for(
                        op,
                        key,
                        None,
                        &wearer.sources.appearance,
                        wearer.snapshot.combat_mode(),
                    )?;
                    match self
                        .visibility
                        .service
                        .replace_equipment_blueprint(&visibility)
                    {
                        Ok(()) => {}
                        Err(crate::visibility_service::VisibilityServiceError::Capacity) => {
                            return Ok(false);
                        }
                        Err(e) => return Err(format!("exchange appearance: {e:?}")),
                    }
                    for (id, _, trigger) in op.equipment_triggers() {
                        if trigger != bace_emotes::ItemTrigger::Unwield {
                            return Err("unexpected exchange trigger".into());
                        }
                        let location = op
                            .ticket
                            .proposal
                            .changes
                            .iter()
                            .find(|c| c.after.id == id)
                            .and_then(|c| c.before.as_ref())
                            .and_then(|before| match before.place {
                                bace_inventory::ItemPlace::Contained { equipped, .. } => {
                                    Some(equipped)
                                }
                                _ => None,
                            })
                            .ok_or("missing exchange wield location")?;
                        let saved = self
                            .online_saves
                            .inventory_baseline(w.pair.ids()[1 - i], id.0)
                            .ok_or("missing transferred equipment")?;
                        broadcasts.extend(self.item_broadcasts(
                            op,
                            id,
                            &saved.entity.state,
                            trigger as u32,
                            &mut limits,
                        )?);
                        unwielded.insert(id);
                        unwield(&mut steps, &mut public, me, id, location, &visibility.model);
                    }
                    gear_messages = self.equipment_messages(op, &wearer.sources.dat)?;
                    gear_messages.append(op, 0, &mut steps)?;
                    motion = gear.motions.iter().find(|m| m.actor == me).copied();
                }
                let moved = s.transfers.first().ok_or("empty exchange")?.0;
                if gift && i == 1 && s.contents.is_none() {
                    created = self.exchange_description(w, me.0, moved)?;
                    steps.push(P::Create(&created));
                }
                let mut incoming = Vec::new();
                let mut gift_root = None;
                for &(id, from) in &s.transfers {
                    let after = &s
                        .ticket
                        .proposal
                        .changes
                        .iter()
                        .find(|c| c.after.id == id)
                        .ok_or("missing transfer")?
                        .after;
                    let bace_inventory::ItemPlace::Contained {
                        container, slot, ..
                    } = after.place
                    else {
                        return Err("exchange placement not contained".into());
                    };
                    // Only the root changes container. Child identities move
                    // between private replication sets with their parent.
                    if !w.pair.ids().contains(&container.0) {
                        if from == me {
                            deletions.push(id);
                        } else {
                            additions.push(id);
                        }
                        continue;
                    }
                    let put = Event::PutInContainer {
                        object_id: id.0,
                        container_id: container.0,
                        placement: slot as i32,
                        container_type: if after.is_container {
                            1
                        } else if after.pack_slot {
                            2
                        } else {
                            0
                        },
                    };
                    if from != me {
                        additions.push(id);
                        incoming.push((slot, id, put));
                    } else if let A::Give { item, .. } = w.action
                        && item != id
                    {
                        let remainder = &s
                            .ticket
                            .proposal
                            .changes
                            .iter()
                            .find(|c| c.after.id == item)
                            .ok_or("missing split remainder")?
                            .after;
                        steps.push(P::Stack {
                            item,
                            quantity: remainder.stack,
                            value: remainder.unit_value.saturating_mul(remainder.stack),
                        });
                    } else {
                        if gift {
                            if !unwielded.contains(&id) {
                                steps.push(P::Remove(id));
                            }
                            gift_root = Some((id, put));
                        } else {
                            if !unwielded.contains(&id) {
                                steps.push(P::Container { item: id, value: 0 });
                            }
                            steps.push(P::Delete(id));
                        }
                        deletions.push(id);
                    }
                }
                incoming.sort_by_key(|v| v.0);
                for (_, id, put) in incoming {
                    if let Some(contents) = &s.contents {
                        contents.describe(id, &mut steps)?;
                    } else if !gift {
                        steps.push(P::Container {
                            item: id,
                            value: me.0,
                        });
                    }
                    steps.push(P::Event(put));
                }
                steps.push(P::PrivateProperty {
                    property: 5,
                    value: PropertyValue::Int(s.burden[i].min(i32::MAX as u64) as i32),
                });
                if let Some(value) = s.coins[i] {
                    steps.push(P::PrivateProperty {
                        property: 20,
                        value: PropertyValue::Int(value),
                    });
                }
                if let Some((_, ref put)) = gift_root {
                    steps.push(P::Event(put.clone()));
                }
                if let A::Give { amount, .. } = w.action {
                    let name = self
                        .online_saves
                        .baseline(w.pair.ids()[1 - i])
                        .ok_or("missing gift party")?
                        .0
                        .player
                        .name
                        .as_str();
                    let source = self
                        .online_saves
                        .inventory_baseline(w.pair.ids()[1], moved.0)
                        .ok_or("missing gift item")?;
                    let strings = &source.entity.state.properties.strings;
                    let item = strings
                        .iter()
                        .find(|p| amount > 1 && p.id == 20)
                        .or_else(|| strings.iter().find(|p| p.id == 1))
                        .map_or("item", |p| p.value.as_str());
                    let desc = if amount == 1 {
                        item.to_string()
                    } else {
                        format!("{amount} {item}")
                    };
                    chat = if i == 0 {
                        format!("You give {name} {desc}.")
                    } else {
                        format!("{name} gives you {desc}.")
                    };
                    steps.push(P::System {
                        text: &chat,
                        chat_type: 0,
                    });
                    if let Some((id, _)) = gift_root {
                        steps.push(P::Delete(id));
                    }
                    steps.push(P::Effect(bace_wire::CombatEffect::Sound {
                        object_id: w.pair.ids()[1],
                        sound_id: 0x8e,
                        volume: 1.,
                    }));
                } else {
                    steps.push(P::Simple(WeenieError(0x529)));
                    steps.push(P::Event(Event::ResetTrade { who: me.0 }));
                }
            }
            N::Unchanged => return Ok(true),
        }
        let replica = self
            .players
            .replication(me)
            .ok_or("missing exchange replication")?;
        if replica.key != key || replica.binding != binding {
            return Err("exchange replication binding changed".into());
        }
        if additions
            .iter()
            .any(|id| replica.item_properties.contains_key(id))
        {
            return Err("duplicate exchange description".into());
        }
        let mut candidate = motion.map(|_| replica.properties.proposal_copy());
        let motion = motion
            .zip(candidate.as_mut())
            .map(|(m, p)| super::super::equipment_output::project_force_motion(m, p, &mut limits))
            .transpose()?;
        for &id in &additions {
            replica.item_properties.insert(id, sequences()?);
        }
        let result = replica.events.project_inventory_with_actor(
            binding,
            &steps,
            &mut replica.item_properties,
            Some(candidate.as_mut().unwrap_or(&mut replica.properties)),
            object_limits(max),
            limits,
        );
        let batch = match result {
            Ok(batch) => batch,
            Err(e) => {
                for id in additions {
                    replica.item_properties.remove(&id);
                }
                return Err(format!("exchange projection: {e:?}"));
            }
        };
        if let Some(candidate) = candidate {
            replica.properties = candidate;
        }
        for id in deletions {
            replica.item_properties.remove(&id);
        }
        let observers = public
            .into_iter()
            .map(|index| batch.messages[index].clone())
            .chain(motion.iter().cloned())
            .collect::<Vec<_>>();
        if !observers.is_empty() {
            self.retain_observer_messages(vec![(me, observers)])?;
        }
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .chain(motion)
                    .chain(broadcasts)
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(true)
    }
    fn exchange_description(
        &self,
        w: &Work,
        owner: u32,
        item: EntityId,
    ) -> Result<bace_wire::ObjectDescription, String> {
        let saved = self
            .online_saves
            .inventory_baseline(owner, item.0)
            .ok_or("missing exchange item")?;
        let model = w.model.clone().ok_or("missing exchange model")?;
        // Player_Trade.cs:166 tracks the offered object at its actual
        // placement. Trade windows require peace, so ammo has no parent.
        let state = match saved.placement {
            bace_storage_codec::ItemPlacementV2::Contained {
                container,
                equipped,
                ..
            } if container == owner && equipped != 0 && matches!(w.action, A::Add(_)) => {
                let (_, attachments) = crate::player_entry::prepare_entry_attachments(
                    owner,
                    &[(item.0, &saved.entity.state, equipped)],
                    false,
                )?;
                let attachment = attachments.first().ok_or("missing trade attachment")?;
                let mut state =
                    super::super::output::contained_state(&saved.entity.state, &sequences()?);
                state.parent = attachment.parent;
                state.movement = Some(bace_wire::PhysicsMovement::AnimationFrame(
                    attachment.placement,
                ));
                state
            }
            _ => committed_state(saved, &sequences()?)?,
        };
        crate::player_entry::prepare_entry_object(item.0, &saved.entity.state, model, state)
    }
}

// Player_Trade.cs:342–359,385–425. First-person and partner messages use
// different verb forms and go to distinct authenticated recipients.
fn trade_failure_text(n: N, me: EntityId) -> Option<&'static str> {
    Some(match n {
        N::Busy(id) if id == me => "You are too busy to complete the trade!",
        N::Busy(_) => "Your trading partner is too busy to complete the trade!",
        N::Overburdened(id) if id == me => "You are too encumbered to complete the trade!",
        N::Overburdened(_) => "Your trading partner is too encumbered to complete the trade!",
        N::NoSlots(id) if id == me => "You do not have enough free slots to complete the trade!",
        N::NoSlots(_) => {
            "Your trading partner does not have enough free slots to complete the trade!"
        }
        _ => return None,
    })
}

pub(in crate::game_runtime) fn unwield<'a>(
    steps: &mut Vec<P<'a>>,
    public: &mut Vec<usize>,
    actor: EntityId,
    item: EntityId,
    location: u32,
    model: &'a bace_wire::ObjectModel,
) {
    let sound = || {
        P::Effect(bace_wire::CombatEffect::Sound {
            object_id: actor.0,
            sound_id: 0x8d,
            volume: 1.0,
        })
    };
    if location & 0x0370_0000 != 0 {
        public.push(steps.len());
        steps.push(sound());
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
    steps.push(sound());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_trade_failure_messages_address_the_blocked_party() {
        let actor = EntityId(1);
        let partner = EntityId(2);
        for (notice, blocked, other) in [
            (
                N::Busy(actor),
                "You are too busy to complete the trade!",
                "Your trading partner is too busy to complete the trade!",
            ),
            (
                N::Overburdened(actor),
                "You are too encumbered to complete the trade!",
                "Your trading partner is too encumbered to complete the trade!",
            ),
            (
                N::NoSlots(actor),
                "You do not have enough free slots to complete the trade!",
                "Your trading partner does not have enough free slots to complete the trade!",
            ),
        ] {
            assert_eq!(trade_failure_text(notice, actor), Some(blocked));
            assert_eq!(trade_failure_text(notice, partner), Some(other));
        }
        assert_eq!(trade_failure_text(N::RolledBack, partner), None);
    }
}

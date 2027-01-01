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
            if self.endpoint_online(w.pair, i) && !(i == 1 && matches!(n, N::Refused(_))) {
                if self.network_output.len() >= self.limits.messages {
                    return Ok(false);
                }
                self.exchange_batch(w, n, i)?;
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
            N::Closed => windows.retain(|window| !window.pair.keys.contains(&w.pair.keys[0])),
            N::Added(item) => {
                if let Some(window) = windows
                    .iter_mut()
                    .find(|window| window.pair.keys.contains(&w.pair.keys[0]))
                {
                    window.previews.insert(item, w.pair.keys[1]);
                }
            }
            N::Reset | N::Committed | N::RolledBack if !matches!(w.action, A::Give { .. }) => {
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
    fn exchange_batch(&mut self, w: &Work, n: N, i: usize) -> Result<(), String> {
        let key = w.pair.keys[i];
        let binding = w.pair.parties[i];
        let who = w.pair.ids()[0];
        let me = binding.actor;
        let mut additions = Vec::new();
        let mut deletions = Vec::new();
        let mut steps = Vec::new();
        let created;
        let chat;
        if let Some(text) = w.refusal_text {
            steps.push(P::Social(bace_wire::SocialEvent::Transient(text)));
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
            N::Accepted => steps.push(P::Event(Event::AcceptTrade { who })),
            N::Declined => steps.push(P::Event(Event::DeclineTrade { who })),
            N::Closed | N::Reset | N::RolledBack => {
                if let A::Give { item, .. } = w.action {
                    if i == 1 {
                        return Ok(());
                    }
                    steps.push(P::Event(Event::SaveFailed {
                        item_id: item.0,
                        error: 0,
                    }));
                } else {
                    if n == N::Closed {
                        steps.push(P::Event(Event::CloseTrade { reason: 1 }));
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
                            if viewer == key {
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
                            steps.push(P::Remove(id));
                            gift_root = Some((id, put));
                        } else {
                            steps.push(P::Container { item: id, value: 0 });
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
            N::Unchanged => return Ok(()),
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
        for &id in &additions {
            replica.item_properties.insert(id, sequences()?);
        }
        let max = self.limits.message_bytes;
        let result = replica.events.project_inventory_with_actor(
            binding,
            &steps,
            &mut replica.item_properties,
            Some(&mut replica.properties),
            object_limits(max),
            batch_limits(max),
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
        for id in deletions {
            replica.item_properties.remove(&id);
        }
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(())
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
        crate::player_entry::prepare_entry_object(
            item.0,
            &saved.entity.state,
            model,
            committed_state(saved, &sequences()?)?,
        )
    }
}

use super::*;
use bace_inventory::ItemPlace;
use bace_replication::{
    BatchLimits, EventSequencer, InventoryProjection as P, Sequences, SessionBatch,
};
use bace_storage_codec::{ItemSaveV5, PlayerSaveV6};
use bace_wire::{HousingEvent, InventoryEvent, PropertyValue, SimpleGameEvent, WeenieError};

impl GameRuntime {
    pub(super) fn preflight_housing(&mut self, work: &Pending) -> Result<(), String> {
        let operation = work
            .operation
            .as_ref()
            .ok_or("missing housing output preparation")?;
        let replica = self
            .players
            .replication(work.binding.actor)
            .ok_or("housing projection owner missing")?;
        let mut events = EventSequencer::new(work.binding, replica.events.next_sequence());
        let mut props = replica.properties.proposal_copy();
        let mut items = replica
            .item_properties
            .iter()
            .map(|(&id, value)| (id, value.proposal_copy()))
            .collect();
        let _ = render(
            work,
            &operation.inventory.snapshots,
            &mut events,
            &mut props,
            &mut items,
            self.character_assets.as_ref().map(|asset| asset.char_gen()),
            self.limits.message_bytes,
        )?;
        Ok(())
    }

    pub(super) fn publish_housing(&mut self, work: &mut Pending) -> Result<bool, String> {
        // A rejected LastUsedHook lookup is silent (Player_Book.ReadBookPage).
        // Never fall back to a container view or send an unrelated UseDone.
        if matches!(work.mode, Mode::Container(_, _, Some(_))) {
            self.housing.books.remove(&work.key.id);
            return Ok(true);
        }
        if let Phase::Publishing(expected) = work.phase {
            if let Some(index) = self
                .reliable_admissions
                .iter()
                .position(|(_, token, _)| *token & PUBLICATION_MASK == PUBLICATION_PREFIX)
            {
                let (key, token, accepted) = self.reliable_admissions[index];
                if key != work.key || token != expected {
                    return Err("housing publication acknowledgement mismatch".into());
                }
                self.reliable_admissions.remove(index);
                if !accepted && let Some(session) = self.sessions.get_mut(&key) {
                    session.terminated = true;
                }
                return Ok(true);
            }
            return Ok(false);
        }
        if work.critical {
            if work.failure.is_none()
                && let Some((ticket, _)) = &work.ticket
            {
                if matches!(work.mode, Mode::Access(_)) {
                    work.notices = self.guest_notices(work, &ticket.proposal)?;
                }
                let before = &ticket.proposal.before;
                let after = &ticket.proposal.after;
                if before.owner != after.owner || before.hooks_visible != after.hooks_visible {
                    if self.world.is_none() && self.world_job.is_some() {
                        return Ok(false);
                    }
                    self.apply_hook_visibility(after.house, after.hooks_visible)?;
                }
            }
            if work.failure.is_some() {
                self.online_saves.cancel_critical(&[work.context.actor.0])?;
            } else {
                let house = work
                    .prepared
                    .as_ref()
                    .expect("committed dwelling")
                    .source
                    .house
                    .0;
                let rows = work
                    .committed
                    .iter()
                    .filter(|row| row.object_id != house)
                    .cloned()
                    .collect::<Vec<_>>();
                self.online_saves
                    .finish_critical_for(&[work.context.actor.0], &rows)?;
            }
            work.critical = false;
        }
        // Keep unsent messages across output backpressure and never retarget a
        // notice to a later login. Owner logout cannot cancel a committed grant.
        while let Some(notice) = work.notices.front() {
            if self.network_output.len() >= self.limits.messages {
                return Ok(false);
            }
            let current = self.players.entered_binding(notice.key) == Some(notice.binding)
                && self
                    .sessions
                    .get(&notice.key)
                    .is_some_and(|s| !s.terminated && !s.disconnected);
            let notice = work.notices.pop_front().expect("pending guest notice");
            if current {
                self.network_output
                    .push_back(NetworkCommand::SendOrderedBatch {
                        key: notice.key,
                        messages: vec![(9, notice.bytes)],
                    });
            }
        }
        if self
            .sessions
            .get(&work.key)
            .is_none_or(|session| session.terminated || session.disconnected)
        {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }
        if let Some(error) = &work.failure {
            self.diagnostic("info", "game.housing_rejected", error);
        }
        if self.housing.next_publication == !PUBLICATION_MASK {
            return Err("housing publication sequence exhausted".into());
        }
        let counter = self.housing.next_publication + 1;
        let correlation = PUBLICATION_PREFIX | counter;
        let replica = self
            .players
            .replication(work.binding.actor)
            .ok_or("housing output owner missing")?;
        let mut events = EventSequencer::new(work.binding, replica.events.next_sequence());
        let mut props = replica.properties.proposal_copy();
        let mut items = replica
            .item_properties
            .iter()
            .map(|(&id, value)| (id, value.proposal_copy()))
            .collect();
        let batch = render(
            work,
            &work.committed,
            &mut events,
            &mut props,
            &mut items,
            self.character_assets.as_ref().map(|asset| asset.char_gen()),
            self.limits.message_bytes,
        )?;
        replica.events = events;
        replica.properties = props;
        replica.item_properties = items;
        self.housing.next_publication = counter;
        self.network_output
            .push_back(NetworkCommand::SendReliableBatch {
                key: work.key,
                correlation,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|row| (row.queue, row.bytes))
                    .collect(),
            });
        work.phase = Phase::Publishing(correlation);
        Ok(false)
    }
}

fn render(
    work: &Pending,
    rows: &[SaveSnapshot],
    events: &mut EventSequencer,
    props: &mut Sequences,
    items: &mut BTreeMap<EntityId, Sequences>,
    chargen: Option<&bace_dat::CharGen>,
    max: usize,
) -> Result<SessionBatch, String> {
    if matches!(work.mode, Mode::Container(..)) {
        return containers::render(work, events, props, items, chargen, max);
    }
    let limits = BatchLimits {
        max_messages: 256,
        max_bytes: max,
        max_message_bytes: max,
        max_string_bytes: 1024,
    };
    let object_limits = bace_wire::ObjectCodecLimits {
        max_message_bytes: max,
        max_model_entries: 255,
        max_children: 128,
        max_restrictions: 1024,
        max_motion_commands: 32,
        max_string_bytes: 1024,
    };
    if work.failure.is_some() {
        let error = match work.mode {
            Mode::Allegiance(..) => allegiance::error(work),
            Mode::Buy(..) => WeenieError::HouseBuyFailed,
            Mode::Rent(..) => WeenieError::HouseRentFailed,
            Mode::Abandon(_) | Mode::Access(_)
                if work.failure.as_deref() != Some(access::NO_DWELLING) =>
            {
                match work.rejection {
                    Some(bace_gameplay_api::HousingRejection::NotOwner) => {
                        WeenieError::OnlyHouseOwnerCanUseCommand
                    }
                    Some(bace_gameplay_api::HousingRejection::AccessDenied) => {
                        WeenieError::YouAreNotInAllegiance
                    }
                    _ => WeenieError::BadParam,
                }
            }
            Mode::Abandon(_) | Mode::Access(_) => WeenieError::YouMustOwnHouseToUseCommand,
            _ => WeenieError::BadParam,
        };
        // Player_House.HandleActionGuestList and the permission commands
        // report owner and allegiance errors through GameEventWeenieError.
        let failure = if matches!(
            work.mode,
            Mode::Abandon(_) | Mode::Access(_) | Mode::Allegiance(..)
        ) {
            P::Simple(SimpleGameEvent::WeenieError(error.value()))
        } else {
            P::Housing(HousingEvent::Status(error))
        };
        let mut steps = Vec::with_capacity(3);
        if let Mode::Abandon(Some(offer)) = work.mode {
            // ACE Player_Inventory.cs:3240–3249. An interrupted Give is
            // completed by the inventory error alone.
            let cancelled = work.rejection == Some(bace_gameplay_api::HousingRejection::OutOfRange);
            steps.push(P::Event(InventoryEvent::SaveFailed {
                item_id: offer.item.0,
                error: if cancelled {
                    WeenieError::ActionCancelled.value()
                } else {
                    0
                },
            }));
            if !cancelled {
                steps.extend([failure, P::Simple(SimpleGameEvent::UseDone(0))]);
            }
        } else {
            steps.extend([failure, P::Simple(SimpleGameEvent::UseDone(0))]);
        }
        return events
            .project_inventory_with_actor(
                work.binding,
                &steps,
                items,
                Some(props),
                object_limits,
                limits,
            )
            .map_err(|e| format!("housing rejection output: {e:?}"));
    }
    let prepared = work
        .prepared
        .as_ref()
        .ok_or("housing projection source missing")?;
    let source = &prepared.source;
    let state = work
        .ticket
        .as_ref()
        .map_or(&prepared.entry.registration.state, |(ticket, _)| {
            &ticket.proposal.after
        });
    let buy = payment_rows(&source.rules.buy, source)?;
    let rent = payment_rows(&state.rent, source)?;
    let player = rows
        .iter()
        .find(|row| row.object_id == work.binding.actor.0)
        .map(|row| PlayerSaveV6::decode_or_migrate(&row.bytes))
        .transpose()
        .map_err(|e| e.to_string())?;
    let owner_name = if state.owner == Some(work.binding.actor) {
        player
            .as_ref()
            .map_or(prepared.owner_name.as_str(), |p| p.player.name.as_str())
    } else {
        prepared.owner_name.as_str()
    };
    let owner = state.owner.map_or(0, |id| id.0);
    let profile = HousingEvent::Profile {
        crystal: source.slumlord.0,
        profile: bace_wire::HouseProfile {
            dwelling_id: source.house_id,
            owner_id: owner,
            owner_name,
            bitmask: u32::from(source.enabled) | (u32::from(source.rules.requires_monarch) << 1),
            min_level: if source.rules.minimum_level == 0 {
                -1
            } else {
                source.rules.minimum_level as i32
            },
            max_level: -1,
            min_allegiance_rank: if source.rules.minimum_rank == 0 {
                -1
            } else {
                source.rules.minimum_rank as i32
            },
            max_allegiance_rank: -1,
            maintenance_free: state.maintenance_free,
            house_type: source.house_type,
            buy: &buy,
            rent: &rent,
        },
    };
    let data = HousingEvent::Data(bace_wire::HouseData {
        buy_time: u32::try_from(state.purchased_at).map_err(|_| "housing purchase time width")?,
        rent_time: u32::try_from(state.period_start).map_err(|_| "housing rent time width")?,
        house_type: source.house_type,
        maintenance_free: state.maintenance_free,
        buy: &buy,
        rent: &rent,
        position: source.position,
    });
    let mut created = BTreeMap::new();
    if let Some(inventory) = &work.inventory {
        for change in inventory
            .1
            .proposal
            .changes
            .iter()
            .filter(|c| c.before.is_none())
        {
            let id = change.after.id;
            if items.contains_key(&id) || items.len() >= 1024 {
                return Err("housing new item sequence capacity".into());
            }
            let row = rows
                .iter()
                .find(|row| row.object_id == id.0)
                .ok_or("housing grant snapshot missing")?;
            let saved = ItemSaveV5::decode(&row.bytes).map_err(|e| e.to_string())?;
            let appearance = work
                .grants
                .as_ref()
                .and_then(|grants| grants.appearance.as_ref())
                .ok_or("housing grant appearance missing")?;
            let chargen = chargen.ok_or("housing grant DAT missing")?;
            let sequences =
                Sequences::new(256).map_err(|e| format!("housing item sequence: {e:?}"))?;
            let object = crate::player_entry::prepare_entry_object(
                id.0,
                &saved.entity.state,
                crate::player_entry::prepare_item_model(
                    &saved.entity.state,
                    &appearance.borrowed(chargen),
                )?,
                super::super::inventory::output::committed_state(&saved, &sequences)?,
            )?;
            items.insert(id, sequences);
            created.insert(id, object);
        }
    }
    let mut steps = Vec::new();
    let mut removed = Vec::new();
    if let Some(inventory) = &work.inventory {
        for change in &inventory.1.proposal.changes {
            let after = &change.after;
            if let Some(before) = &change.before {
                if after.place == ItemPlace::Removed {
                    steps.push(P::Remove(after.id));
                    removed.push(after.id);
                } else if before.stack != after.stack {
                    steps.push(P::Stack {
                        item: after.id,
                        quantity: after.stack,
                        value: after
                            .stack
                            .checked_mul(after.unit_value)
                            .ok_or("housing item value overflow")?,
                    });
                }
            } else {
                let ItemPlace::Contained {
                    container,
                    equipped: 0,
                    ..
                } = after.place
                else {
                    return Err("housing unexpected grant destination".into());
                };
                steps.push(P::Create(
                    created
                        .get(&after.id)
                        .ok_or("housing grant description missing")?,
                ));
                steps.push(P::Event(InventoryEvent::PutInContainer {
                    object_id: after.id.0,
                    container_id: container.0,
                    placement: 0,
                    container_type: if after.pack_slot { 2 } else { 0 },
                }));
            }
        }
        let player = player.as_ref().ok_or("missing housing player snapshot")?;
        for property in [5, 20] {
            steps.push(P::PrivateProperty {
                property,
                value: PropertyValue::Int(source::int(&player.player.entity.state, property)),
            });
        }
    }
    let guest_list;
    match work.mode {
        Mode::Container(..) => return Err("unexpected housing container profile".into()),
        Mode::Profile(_) => steps.push(P::Housing(profile)),
        Mode::Query => steps.push(P::Housing(data)),
        Mode::Allegiance(..) => {
            let text = prepared
                .access
                .as_ref()
                .and_then(|p| p.feedback.as_deref())
                .ok_or("missing allegiance dwelling reply")?;
            steps.push(P::System {
                text,
                chat_type: bace_wire::ChatMessageType::Broadcast as u32,
            });
        }
        Mode::Access(_) => {
            let panel = prepared.access.as_ref().ok_or("missing access panel")?;
            guest_list = panel.guests(state)?;
            steps.push(P::Housing(HousingEvent::AccessList(
                bace_wire::HouseAccess {
                    version: bace_wire::HOUSE_RECORD_VERSION,
                    bitmask: access::Panel::bitmask(state),
                    monarch_id: state.allegiance_monarch.map_or(0, |id| id.0),
                    guests: &guest_list,
                    roommates: &panel.roommates,
                },
            )));
            if let Some(text) = &panel.feedback {
                steps.push(P::System {
                    text,
                    chat_type: bace_wire::ChatMessageType::Broadcast as u32,
                });
            }
        }
        Mode::Buy(..) => {
            steps.push(P::Housing(HousingEvent::Transaction));
            steps.push(P::System {
                text: "Congratulations! You now own this dwelling.",
                chat_type: bace_wire::ChatMessageType::Broadcast as u32,
            });
            steps.push(P::Housing(data));
            steps.push(P::Housing(profile));
        }
        Mode::Rent(..) => {
            steps.push(P::Housing(profile));
            if state.owner == Some(work.binding.actor)
                || prepared.entry.registration.owner_account == Some(work.binding.account.0)
            {
                steps.push(P::Housing(data));
            }
            steps.push(P::System {
                text: if state.rent.iter().all(|p| p.paid == p.required) {
                    "Maintenance paid."
                } else {
                    "Maintenance partially paid."
                },
                chat_type: bace_wire::ChatMessageType::Broadcast as u32,
            });
        }
        Mode::Abandon(_) | Mode::Due(_) if owner == 0 => {
            if matches!(work.mode, Mode::Abandon(_)) {
                steps.push(P::System {
                    text: "You abandon your house!",
                    chat_type: bace_wire::ChatMessageType::Broadcast as u32,
                });
            }
            steps.push(P::Housing(HousingEvent::Status(
                WeenieError::HouseAbandoned,
            )));
        }
        Mode::Due(_) => steps.push(P::Housing(data)),
        Mode::Abandon(_) => return Err("housing abandonment retained owner".into()),
    }
    steps.push(P::Simple(SimpleGameEvent::UseDone(0)));
    let batch = events
        .project_inventory_with_actor(
            work.binding,
            &steps,
            items,
            Some(props),
            object_limits,
            limits,
        )
        .map_err(|e| format!("housing output: {e:?}"))?;
    for id in removed {
        items.remove(&id);
    }
    Ok(batch)
}

fn payment_rows<'a>(
    source_rows: &[bace_housing::HousePayment],
    source: &'a source::Source,
) -> Result<Vec<bace_wire::HousePayment<'a>>, String> {
    source_rows
        .iter()
        .map(|row| {
            let names = source
                .names
                .get(&row.template)
                .ok_or("housing payment name missing")?;
            Ok(bace_wire::HousePayment {
                num: i32::try_from(row.required).map_err(|_| "housing required payment width")?,
                paid: i32::try_from(row.paid).map_err(|_| "housing paid payment width")?,
                weenie_id: row.template,
                name: &names.0,
                plural_name: &names.1,
            })
        })
        .collect()
}

impl GameRuntime {
    pub(in crate::game_runtime) fn publish_house_boot(
        &mut self,
        issuer: ActionContext,
        guest: CharacterBinding,
        committed: bool,
    ) -> Result<bool, String> {
        let owner = CharacterBinding {
            account: issuer.account,
            session: issuer.session,
            actor: issuer.actor,
        };
        let online = |binding| {
            self.sessions.iter().find_map(|(key, s)| {
                let l = s.loading.as_ref()?;
                (!s.disconnected && !s.terminated && l.loaded.binding == binding)
                    .then_some((*key, l.loaded.player.player.name.clone()))
            })
        };
        let owner = online(owner);
        let visitor = online(guest);
        let mut notices = Vec::new();
        if let Some((key, _)) = &owner {
            let guest = visitor.as_ref().map_or("a visitor", |(_, n)| n.as_str());
            notices.push((
                *key,
                if committed {
                    format!("Booted {guest} from your house.")
                } else {
                    format!("Unable to boot {guest} from your house.")
                },
            ));
        }
        if committed && let Some((key, _)) = visitor {
            let name = owner.as_ref().map_or("The owner", |(_, n)| n.as_str());
            notices.push((key, format!("{name} has booted you from their house.")));
        }
        if self.network_output.len() + notices.len() > self.limits.messages {
            return Ok(false);
        }
        let packets = notices
            .into_iter()
            .map(|(key, text)| {
                let bytes = bace_wire::ChatMessage::System {
                    text: &text,
                    chat_type: bace_wire::ChatMessageType::Broadcast as u32,
                }
                .encode()
                .map_err(|e| e.to_string())?;
                Ok(NetworkCommand::SendOrderedBatch {
                    key,
                    messages: vec![(9, bytes)],
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        self.network_output.extend(packets);
        Ok(true)
    }
}

use super::*;
impl VisibilityService {
    pub(crate) fn lock_incarnation(&self, id: EntityId) -> Option<u64> {
        Some(self.objects.get(&id)?.blueprint.incarnation)
    }

    /// ACE GameMessagePublicUpdatePropertyBool uses the target's property
    /// counter once for the entire audience. UIQueue is reliable queue 9.
    pub(crate) fn project_lock_change(
        &mut self,
        id: EntityId,
        locked: bool,
    ) -> Result<ReplicationMessage, VisibilityServiceError> {
        use bace_replication::SequenceKind::PropertyBool;
        let object = self
            .objects
            .get_mut(&id)
            .ok_or(VisibilityServiceError::Stale)?;
        let bytes = bace_wire::PropertyUpdate {
            sequence: (object.sequences.current(PropertyBool, 3) as u8).wrapping_add(1),
            object_id: Some(id.0),
            property: 3,
            value: bace_wire::PropertyValue::Bool(locked),
        }
        .encode()
        .map_err(|_| VisibilityServiceError::Projection)?;
        if bytes.len() > self.limits.codec.max_message_bytes {
            return Err(VisibilityServiceError::Capacity);
        }
        object
            .sequences
            .advance(PropertyBool, 3)
            .map_err(|_| VisibilityServiceError::Capacity)?;
        Ok(ReplicationMessage { queue: 9, bytes })
    }

    /// ACE's ForceObjectDescSend replies with the current model and the next
    /// visual sequence. Limit the lookup to self and committed visibility.
    pub fn project_requested_appearance(
        &mut self,
        key: SessionKey,
        id: EntityId,
        players: &mut PlayerService,
    ) -> Result<Option<Vec<u8>>, VisibilityServiceError> {
        use bace_replication::SequenceKind as K;

        if self
            .observers
            .get(&key)
            .is_none_or(|observer| id != observer.binding.actor && !observer.knowledge.visible(id))
        {
            return Ok(None);
        }
        let Some(object) = self.objects.get_mut(&id) else {
            return Ok(None);
        };
        let sequences = players
            .replication(id)
            .map_or(&mut object.sequences, |player| &mut player.properties);
        let bytes = bace_wire::AppearanceUpdate {
            object_id: id.0,
            model: object.blueprint.description.model.clone(),
            instance_sequence: sequences.current(K::ObjectInstance, 0),
            visual_sequence: sequences.current(K::ObjectVisualDesc, 0).wrapping_add(1),
        }
        .encode(self.limits.codec.max_model_entries)
        .map_err(|_| VisibilityServiceError::Projection)?;
        if bytes.len() > self.limits.codec.max_message_bytes {
            return Err(VisibilityServiceError::Capacity);
        }
        sequences
            .advance(K::ObjectVisualDesc, 0)
            .map_err(|_| VisibilityServiceError::Capacity)?;
        Ok(Some(bytes))
    }

    /// Allocate one canonical nonplayer motion sequence. The caller retains
    /// these exact bytes while reliable observer publication catches up.
    pub fn project_object_motion(
        &mut self,
        object: EntityId,
        view: &bace_wire::MovementDescription,
    ) -> Result<ReplicationMessage, VisibilityServiceError> {
        let source = self
            .objects
            .get_mut(&object)
            .ok_or(VisibilityServiceError::Stale)?;
        bace_replication::project_server_motion(
            object.0,
            view,
            &mut source.sequences,
            bace_replication::BatchLimits {
                max_messages: 1,
                max_bytes: self.limits.codec.max_message_bytes,
                max_message_bytes: self.limits.codec.max_message_bytes,
                max_string_bytes: self.limits.codec.max_string_bytes,
            },
        )
        .map_err(|_| VisibilityServiceError::Projection)
    }
    pub fn accept_views(
        &mut self,
        outcome: &ObjectViewOutcome,
        players: &mut PlayerService,
    ) -> Result<(), VisibilityServiceError> {
        self.accept_views_inner(outcome, Some(players))
    }
    pub(super) fn accept_views_inner(
        &mut self,
        outcome: &ObjectViewOutcome,
        mut players: Option<&mut PlayerService>,
    ) -> Result<(), VisibilityServiceError> {
        let Some((&key, _)) = self
            .observers
            .iter()
            .find(|(_, o)| o.view_query == Some(outcome.correlation))
        else {
            return Ok(());
        };
        self.observers.get_mut(&key).expect("found").view_query = None;
        let delta = self.observers[&key]
            .knowledge
            .pending()
            .ok_or_else(|| VisibilityServiceError::ProjectionDetail {
                object: 0,
                reason: "object view arrived without staged knowledge".into(),
            })?
            .clone();
        let snapshot = match &outcome.result {
            Ok(s)
                if s.binding == delta.binding
                    && s.observer_epoch == delta.observer_epoch
                    && s.tick >= delta.tick =>
            {
                s
            }
            _ => return self.discard(key, delta.ticket),
        };
        if snapshot
            .views
            .iter()
            .any(|(id, view)| view.is_err() || !self.objects.contains_key(id))
        {
            return self.discard(key, delta.ticket);
        }
        // A player teleport has a retained F751/F748/state obligation. Generic
        // visibility must not consume its epoch first, or publish a future pose
        // before that canonical sequence. Older in-flight views are also stale.
        for (id, view) in &snapshot.views {
            if let Some(r) = players.as_mut().and_then(|p| p.replication(*id))
                && view.as_ref().is_ok_and(|view| {
                    view.epoch
                        != r.properties
                            .current(bace_replication::SequenceKind::ObjectTeleport, 0)
                })
            {
                return self.discard(key, delta.ticket);
            }
        }
        // Prepare the whole accepted snapshot before advancing any shared
        // object/player sequence owner. A transient incomplete movement view
        // must release this unpublished knowledge ticket, not leave the
        // observer permanently Busy after a partial projection.
        // Stage only changed projections. Idle views still commit their tick
        // after validation, preventing older reads from rolling a pose back.
        let mut prepared = Vec::new();
        for (index, (id, view)) in snapshot.views.iter().enumerate() {
            let view = view.as_ref().expect("checked");
            let object = self.objects.get(id).expect("checked");
            if snapshot.tick < object.tick {
                continue;
            }
            let source = &object.blueprint.description;
            let public_state = players
                .as_mut()
                .and_then(|p| p.replication(*id))
                .and_then(|r| r.public_physics_state);
            let force = *id == delta.binding.actor && self.observers[&key].force_self;
            if !force
                && object.projection.as_ref().is_some_and(|p| {
                    object.projection_revision == object.blueprint.revision
                        && p.view == *view
                        && p.description.model == source.model
                        && p.description.game == source.game
                        && public_state.is_none_or(|state| {
                            p.description.physics.state
                                == (state | if view.held { 0x01000000 } else { 0 })
                        })
                })
            {
                continue;
            }
            let (mut sequences, public_state) =
                if let Some(replication) = players.as_mut().and_then(|p| p.replication(*id)) {
                    (
                        replication.properties.proposal_copy(),
                        replication.public_physics_state,
                    )
                } else {
                    (object.sequences.proposal_copy(), None)
                };
            let projection = match ObjectProjection::prepare_with_public_state(
                source,
                view.clone(),
                object.projection.as_ref(),
                &mut sequences,
                self.limits.codec,
                force,
                public_state,
            ) {
                Ok(projection) => projection,
                Err(bace_replication::SessionProjectionError::InvalidProjection) => {
                    // The owner may be between a server-movement transition
                    // and its next complete view. A new query can retry it;
                    // no wire bytes or sequence changes have been committed.
                    return self.discard(key, delta.ticket);
                }
                Err(error) => {
                    self.discard(key, delta.ticket)?;
                    return Err(VisibilityServiceError::ProjectionDetail {
                        object: id.0,
                        reason: format!("accepted object view: {error:?}"),
                    });
                }
            };
            prepared.push((index, projection, sequences, force));
        }
        let mut prepared = prepared.into_iter().peekable();
        for (index, (id, _)) in snapshot.views.iter().enumerate() {
            let object = self.objects.get_mut(id).expect("checked");
            let Some((_, projection, sequences, force)) = prepared.next_if(|(i, ..)| *i == index)
            else {
                object.tick = object.tick.max(snapshot.tick);
                continue;
            };
            if let Some(replication) = players.as_mut().and_then(|p| p.replication(*id)) {
                replication.properties = sequences;
            } else {
                object.sequences = sequences;
            }
            object.version = object
                .version
                .checked_add(1)
                .ok_or(VisibilityServiceError::Capacity)?;
            object.tick = snapshot.tick;
            object.projection = Some(projection);
            object.projection_revision = object.blueprint.revision;
            if force {
                self.observers.get_mut(&key).expect("observer").force_self = false;
            }
        }
        let o = &self.observers[&key];
        let mut messages = Vec::new();
        let mut sent = BTreeMap::new();
        let mut self_sent = None;
        for id in &delta.removes {
            if let Some(old) = o.sent.get(id) {
                delivery::append_deletes(&mut messages, &old.blueprint);
            }
        }
        for (id, _) in &snapshot.views {
            let object = &self.objects[id];
            let p = object.projection.as_ref().ok_or_else(|| {
                VisibilityServiceError::ProjectionDetail {
                    object: id.0,
                    reason: "accepted view has no prepared projection".into(),
                }
            })?;
            if *id == o.binding.actor {
                self_sent = Some(
                    project_self_view(object, p, o.self_sent, self.limits.codec, &mut messages)
                        .map_err(|error| VisibilityServiceError::ProjectionDetail {
                            object: id.0,
                            reason: format!("self refresh: {error:?}"),
                        })?,
                );
                continue;
            }
            // PlayerCommands.HandleObjSend removes tracked objects, then tracks
            // them again. Only replay objects still in the accepted view. An
            // ordinary create (including an incarnation replacement) wins.
            let create = delta.creates.binary_search(id).is_ok();
            let resend = !create
                && o.resend_creatures_only.is_some_and(|creatures_only| {
                    !creatures_only || object.blueprint.description.game.item_type & 0x10 != 0
                })
                && o.sent.contains_key(id);
            if resend {
                delivery::append_deletes(&mut messages, &o.sent[id].blueprint);
            }
            if resend || (create && object.dropper != Some(key)) {
                messages.push(ReplicationMessage {
                    queue: 10,
                    bytes: if let Some(door) = &object.door {
                        door.create(p, &object.sequences, self.limits.codec)?
                    } else {
                        p.create.clone()
                    },
                });
                for child in &object.blueprint.children {
                    messages.push(ReplicationMessage {
                        queue: 10,
                        bytes: child.encode_create(self.limits.codec).map_err(|error| {
                            VisibilityServiceError::ProjectionDetail {
                                object: child.object_id,
                                reason: format!("new attachment create: {error:?}"),
                            }
                        })?,
                    });
                }
            } else if let Some(previous) = o.sent.get(id) {
                if previous.blueprint.revision != object.blueprint.revision {
                    for old in &previous.blueprint.children {
                        if !object.blueprint.children.iter().any(|child| {
                            child.object_id == old.object_id
                                && child.physics.sequences.instance
                                    == old.physics.sequences.instance
                        }) {
                            messages.push(ReplicationMessage {
                                queue: 10,
                                bytes: ObjectControl::Delete {
                                    object_id: old.object_id,
                                    instance_sequence: old.physics.sequences.instance,
                                }
                                .encode(),
                            });
                        }
                    }
                    for child in &object.blueprint.children {
                        match previous.blueprint.children.iter().find(|old| {
                            old.object_id == child.object_id
                                && old.physics.sequences.instance
                                    == child.physics.sequences.instance
                        }) {
                            None => messages.push(ReplicationMessage {
                                queue: 10,
                                bytes: child.encode_create(self.limits.codec).map_err(|error| {
                                    VisibilityServiceError::ProjectionDetail {
                                        object: child.object_id,
                                        reason: format!("changed attachment create: {error:?}"),
                                    }
                                })?,
                            }),
                            Some(old) if **old != **child => messages.push(ReplicationMessage {
                                queue: 10,
                                bytes: child.encode_update(self.limits.codec).map_err(|error| {
                                    VisibilityServiceError::ProjectionDetail {
                                        object: child.object_id,
                                        reason: format!("changed attachment update: {error:?}"),
                                    }
                                })?,
                            }),
                            _ => {}
                        }
                    }
                    messages.push(ReplicationMessage {
                        queue: 10,
                        bytes: p
                            .description
                            .encode_update(self.limits.codec)
                            .map_err(|error| VisibilityServiceError::ProjectionDetail {
                                object: id.0,
                                reason: format!("changed root update: {error:?}"),
                            })?,
                    });
                } else if previous.version != object.version {
                    messages.extend(p.refresh_messages(self.limits.codec).map_err(|error| {
                        VisibilityServiceError::ProjectionDetail {
                            object: id.0,
                            reason: format!("observer refresh: {error:?}"),
                        }
                    })?);
                }
            }
            let door_order = object.door.as_ref().map_or(0, |d| d.order);
            if !create
                && !resend
                && let Some(door) = &object.door
                && let Some(old) = o.sent.get(id)
            {
                door.missed(old.door_order, &mut messages);
            }
            if create
                || o.sent.get(id).is_none_or(|old| {
                    old.door_order != door_order
                        || old.version != object.version
                        || old.blueprint.revision != object.blueprint.revision
                })
            {
                sent.insert(
                    *id,
                    Sent {
                        door_order,
                        blueprint: object.blueprint.clone(),
                        version: object.version,
                    },
                );
            }
        }
        match self.publish_with_self(key, delta.ticket, messages, sent, delta.removes, self_sent) {
            Err(VisibilityServiceError::Capacity) => {
                // Nothing was submitted. Keep the exact staged knowledge plan;
                // reacquire accepted views when retained reliable capacity frees.
                let correlation = self.next()?;
                let observer = self.observers.get_mut(&key).expect("found");
                observer.view_request = Some(ObjectViewRequest {
                    correlation,
                    binding: observer.binding,
                    entities: snapshot.views.iter().map(|(id, _)| *id).collect(),
                });
                Ok(())
            }
            Ok(()) => {
                self.observers
                    .get_mut(&key)
                    .expect("published observer")
                    .resend_creatures_only = None;
                // Only the initial transition reuses the inventory object.
                // Later re-entry must get a normal ObjectCreate.
                for id in delta.creates {
                    if let Some(object) = self.objects.get_mut(&id)
                        && object.dropper == Some(key)
                    {
                        object.dropper = None;
                    }
                }
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
    fn discard(&mut self, key: SessionKey, ticket: u64) -> Result<(), VisibilityServiceError> {
        let o = self.observers.get_mut(&key).expect("found");
        if let Some(snapshot) = o.knowledge.discard_unpublished(ticket).map_err(|error| {
            VisibilityServiceError::ProjectionDetail {
                object: o.binding.actor.0,
                reason: format!("unpublished view discard: {error:?}"),
            }
        })? {
            o.buffer = snapshot.candidates;
        }
        Ok(())
    }
}

fn project_self_view(
    object: &Object,
    projection: &ObjectProjection,
    previous: Option<SelfSent>,
    limits: ObjectCodecLimits,
    messages: &mut Vec<ReplicationMessage>,
) -> Result<SelfSent, bace_replication::SessionProjectionError> {
    let incarnation = object.blueprint.incarnation;
    let sequences = projection.description.physics.sequences;
    let previous = previous.filter(|old| {
        old.incarnation == incarnation && old.sequences.instance == sequences.instance
    });
    if previous.is_none_or(|old| old.sequences.state != sequences.state) {
        messages.push(projection.state_message());
    }
    let server_motion_changed = projection
        .view
        .motion
        .as_ref()
        .is_ok_and(|motion| motion.as_ref().is_some_and(|m| !m.autonomous))
        && previous.is_none_or(|old| old.sequences.movement != sequences.movement);
    // Another observer can advance the shared projection from gesture onset
    // to an autonomous slide before the caster is sampled. Send the missed
    // server stamp once. Further key presses keep client prediction.
    let missed_stop = if !server_motion_changed
        && previous.is_none_or(|old| old.sequences.server_control != sequences.server_control)
    {
        projection.missed_cast_stop_message(limits)?
    } else {
        None
    };
    // GDLE Moves.cpp sends ordinary position changes at one-second intervals.
    // At 30 simulation ticks per second, leave the manual client predicting
    // between reports. Force/teleport epochs and new server motions bypass
    // the cadence. Never replay the client's own autonomous F74C to it.
    let position_due = previous.is_none_or(|old| {
        old.sequences.force_position != sequences.force_position
            || old.sequences.teleport != sequences.teleport
            || old.sequences.position != sequences.position
                && (server_motion_changed
                    || missed_stop.is_some()
                    || object.tick.saturating_sub(old.position_tick) >= 30)
    });
    let mut sent = SelfSent {
        incarnation,
        sequences,
        position_tick: object.tick,
    };
    if position_due {
        messages.push(projection.position_message()?);
    } else if let Some(old) = previous {
        sent.sequences.position = old.sequences.position;
        sent.position_tick = old.position_tick;
    }
    if server_motion_changed {
        messages.extend(projection.motion_message(limits)?);
    } else if let Some(stop) = missed_stop {
        messages.push(stop);
    }
    Ok(sent)
}

impl VisibilityService {
    /// Replace the current description while retaining its generation,
    /// accepted pose, equipment, attachments and all previously pinned batches.
    pub(crate) fn replace_barber_model(
        &mut self,
        key: SessionKey,
        actor: EntityId,
        model: &bace_wire::ObjectModel,
        setup: u32,
        motion: u32,
    ) -> Result<bool, String> {
        let old = &self
            .objects
            .get(&actor)
            .filter(|o| o.blueprint.incarnation == key.generation)
            .ok_or("stale barber visibility")?
            .blueprint;
        let mut description = (*old.description).clone();
        description.model = model.clone();
        description.physics.options.setup = Some(setup);
        description.physics.options.motion_table = Some(motion);
        match self.register_object(
            key.generation,
            old.revision
                .checked_add(1)
                .ok_or("barber object revision exhausted")?,
            old.admitted_tick,
            Arc::new(description),
            old.children.clone(),
        ) {
            Ok(()) => Ok(true),
            Err(VisibilityServiceError::Busy | VisibilityServiceError::Capacity) => Ok(false),
            Err(e) => Err(format!("barber visibility {e:?}")),
        }
    }
}

use super::*;
mod doors;
mod dwelling;
mod ground;
mod resend;
mod retirements;
mod trade;
use bace_gameplay_api::SessionId;
use bace_types::AccountId;
use bace_wire::*;
fn key(id: u16) -> SessionKey {
    SessionKey { id, generation: 1 }
}
fn binding(id: u32) -> CharacterBinding {
    CharacterBinding {
        session: SessionId(u64::from(id)),
        account: AccountId(u64::from(id)),
        actor: EntityId(id),
    }
}
fn limits() -> VisibilityLimits {
    VisibilityLimits {
        observers: 4,
        objects: 16,
        known_per_observer: 8,
        batch_bytes: 256,
        retained_bytes: 8192,
        codec: ObjectCodecLimits {
            max_message_bytes: 256,
            max_model_entries: 32,
            max_children: 8,
            max_restrictions: 8,
            max_motion_commands: 8,
            max_string_bytes: 64,
        },
    }
}
pub(crate) fn description(id: u32) -> Arc<ObjectDescription> {
    Arc::new(ObjectDescription {
        object_id: id,
        model: ObjectModel::default(),
        physics: PhysicsDescription {
            state: 0,
            options: PhysicsOptions::default(),
            sequences: bace_replication::physics_sequences(&Sequences::new(10).unwrap()),
        },
        game: ObjectGameData {
            name: "fixture".into(),
            class_id: 1,
            icon_id: 0x06000001,
            item_type: 16,
            description_flags: 0,
            options: ObjectGameOptions::default(),
        },
    })
}

#[test]
fn observer_batch_caps_phases_and_wraps_past_a_removed_cursor() {
    let mut service = VisibilityService::new(VisibilityLimits {
        observers: 66,
        ..limits()
    })
    .unwrap();
    for id in 1..=66 {
        service.bind(key(id), binding(u32::from(id))).unwrap();
    }

    let first: Vec<_> = service.observer_batch().into_iter().flatten().collect();
    assert_eq!(first, (1..=64).map(key).collect::<Vec<_>>());
    service.cursor = first.last().copied();
    service.unbind(key(64));

    let next: Vec<_> = service.observer_batch().into_iter().flatten().collect();
    assert_eq!(next, (65..=66).chain(1..=62).map(key).collect::<Vec<_>>());
    service.cursor = next.last().copied();
    for id in 4..=66 {
        service.unbind(key(id));
    }
    assert_eq!(
        service
            .observer_batch()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
        [key(1), key(2), key(3)]
    );
}

#[test]
fn visibility_reads_wait_for_adoption_before_admitting_another_batch() {
    let mut service = VisibilityService::new(VisibilityLimits {
        observers: 66,
        ..limits()
    })
    .unwrap();
    for id in 1..=66 {
        service.bind(key(id), binding(u32::from(id))).unwrap();
    }
    let worker = SimulationWorker::spawn(
        bace_simulation::synthetic_scenario(1, 0).unwrap(),
        Default::default(),
    )
    .unwrap();
    let network = NetworkThread::spawn(crate::network::NetworkThreadConfig {
        bind_address: "127.0.0.1:0".parse().unwrap(),
        ..Default::default()
    })
    .unwrap();
    let input = worker.input();
    for _ in 0..2 {
        service.drive(&input, &network, &BTreeSet::new()).unwrap();
    }
    assert!(service.observers[&key(64)].query.is_some());
    assert!(service.observers[&key(65)].query.is_none());
    assert!(service.observers[&key(66)].query.is_none());

    let first = worker
        .visibility_outcomes()
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    assert_eq!(service.observers[&key(1)].query, Some(first.correlation));
    service.accept_visibility(first).unwrap();
    service.drive(&input, &network, &BTreeSet::new()).unwrap();
    assert!(service.observers[&key(65)].query.is_some());
    assert!(service.observers[&key(66)].query.is_none());

    for _ in 0..64 {
        let outcome = worker
            .visibility_outcomes()
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        service.accept_visibility(outcome).unwrap();
    }
    worker.shutdown().unwrap();
    network.shutdown().unwrap();
}

#[test]
fn roster_return_consumes_only_the_retired_observers_exact_admission() {
    for old_was_pressured in [false, true] {
        let mut service = VisibilityService::new(limits()).unwrap();
        let peer = key(1);
        service.bind(peer, binding(1)).unwrap();
        service
            .register_object(1, 1, 0, description(3), vec![])
            .unwrap();
        stage(&mut service, peer, 0, &[3], 1.);
        let retired = service.next().unwrap();
        service
            .observers
            .get_mut(&peer)
            .unwrap()
            .publication
            .as_mut()
            .unwrap()
            .inflight = Some(retired);

        service.unbind(peer);
        service.bind(peer, binding(2)).unwrap();
        stage(&mut service, peer, 1, &[3], 1.);
        let current = service.next().unwrap();
        service
            .observers
            .get_mut(&peer)
            .unwrap()
            .publication
            .as_mut()
            .unwrap()
            .inflight = Some(current);

        assert!(!service.reliable_admission(key(2), retired, true).unwrap());
        if old_was_pressured {
            assert!(service.defer_reliable_admission(peer, retired));
        } else {
            assert!(service.reliable_admission(peer, retired, true).unwrap());
        }
        assert!(!service.knows(peer, EntityId(3)));
        assert!(!service.reliable_admission(peer, retired, true).unwrap());
        assert!(service.reliable_admission(peer, current, true).unwrap());
        assert!(service.knows(peer, EntityId(3)));
    }
}

#[test]
fn pressured_batch_preserves_exact_output_while_another_observer_advances() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service.bind(key(1), binding(1)).unwrap();
    service.bind(key(2), binding(2)).unwrap();
    service
        .register_object(1, 1, 0, description(3), vec![])
        .unwrap();
    for id in 1..=2 {
        stage(&mut service, key(id), 0, &[3], 1.);
        service
            .observers
            .get_mut(&key(id))
            .unwrap()
            .publication
            .as_mut()
            .unwrap()
            .inflight = Some(u64::from(id));
    }
    let original = service.observers[&key(1)]
        .publication
        .as_ref()
        .unwrap()
        .messages
        .clone();
    assert!(!service.defer_reliable_admission(key(1), 2));
    assert!(service.defer_reliable_admission(key(1), 1));
    assert!(!service.reliable_admission(key(1), 1, true).unwrap());
    assert!(service.reliable_admission(key(2), 2, true).unwrap());
    assert!(service.knows(key(2), EntityId(3)));
    assert!(!service.knows(key(1), EntityId(3)));

    let retained = service
        .observers
        .get_mut(&key(1))
        .unwrap()
        .publication
        .as_mut()
        .unwrap();
    assert!(retained.inflight.is_none());
    assert_eq!(retained.messages, original);
    retained.inflight = Some(3);
    assert!(service.reliable_admission(key(1), 3, true).unwrap());
    assert!(service.knows(key(1), EntityId(3)));
    assert!(!service.pending());
}

#[test]
fn private_output_fences_only_its_recipient_during_repeated_observer_updates() {
    let mut service = VisibilityService::new(limits()).unwrap();
    let fenced = key(1);
    let neighbor = key(2);
    let recipients = BTreeSet::from([fenced]);
    let visible = EntityId(3);
    service
        .register_object(1, 1, 0, description(visible.0), vec![])
        .unwrap();
    for key in [fenced, neighbor] {
        service.bind(key, binding(u32::from(key.id))).unwrap();
        stage(&mut service, key, 1, &[visible.0], 1.);
        acknowledge(&mut service, key);
    }

    for tick in 2..=4 {
        let blocked = visibility_read(&mut service, fenced, tick, &[visible.0]);
        let active = visibility_read(&mut service, neighbor, tick, &[visible.0]);
        let reads = service.fence_recipients(&recipients).unwrap();
        service
            .accept_unfenced_visibility(&reads, &BTreeSet::new(), blocked)
            .unwrap();
        service
            .accept_unfenced_visibility(&reads, &BTreeSet::new(), active)
            .unwrap();
        assert!(service.observers[&fenced].view_request.is_none());
        assert!(service.observers[&fenced].publication.is_none());
        assert!(service.knows(fenced, visible));

        let view = object_view_read(&mut service, neighbor, tick, tick as f32);
        assert!(
            !service
                .cancel_fenced_view(&reads, view.correlation)
                .unwrap()
        );
        service.accept_views_inner(&view, None).unwrap();
        assert!(!acknowledge(&mut service, neighbor).is_empty());
    }

    let blocked = visibility_read(&mut service, fenced, 5, &[visible.0]);
    service.accept_visibility(blocked).unwrap();
    let view = object_view_read(&mut service, fenced, 5, 5.);
    let reads = service.fence_recipients(&recipients).unwrap();
    assert!(
        service
            .cancel_fenced_view(&reads, view.correlation)
            .unwrap()
    );
    assert!(service.observers[&fenced].knowledge.pending().is_none());
    assert!(service.knows(fenced, visible));
}

#[test]
fn sustained_actor_fanout_orders_its_audience_while_a_fresh_mover_gets_wire_positions() {
    let mut service = VisibilityService::new(limits()).unwrap();
    let observer = key(1);
    let remote = key(2);
    let mover = key(3);
    let approaching = key(4);
    let source = EntityId(10);
    let neighbor = EntityId(11);
    for (i, key) in [observer, remote, mover, approaching]
        .into_iter()
        .enumerate()
    {
        service
            .bind(key, binding(u32::try_from(i).unwrap() + 1))
            .unwrap();
    }
    for entity in [source, neighbor, binding(3).actor] {
        service
            .register_object(1, 1, 0, description(entity.0), vec![])
            .unwrap();
    }
    stage(&mut service, observer, 1, &[source.0], 1.);
    assert!(service.pending_for_actor(source));
    acknowledge(&mut service, observer);
    stage(&mut service, remote, 1, &[neighbor.0], 1.);
    assert!(
        !service.pending_for_actor(source),
        "independent publication can drain separately"
    );
    acknowledge(&mut service, remote);

    let protected = BTreeSet::from([source]);
    for (tick, x) in [(30, 2.0), (60, 3.0), (90, 4.0)] {
        let mut recipients = BTreeSet::new();
        service.fence_gameplay_recipients(&protected, &mut recipients);
        assert_eq!(recipients, BTreeSet::from([observer]));
        let affected = visibility_read(&mut service, observer, tick, &[source.0]);
        let independent = visibility_read(&mut service, remote, tick, &[neighbor.0]);
        let fresh = visibility_read(&mut service, mover, tick, &[neighbor.0]);
        let learns_source =
            visibility_read(&mut service, approaching, tick, &[source.0, neighbor.0]);
        let reads = service.fence_recipients(&recipients).unwrap();
        for outcome in [affected, independent, fresh, learns_source] {
            service
                .accept_unfenced_visibility(&reads, &protected, outcome)
                .unwrap();
        }
        assert!(service.observers[&observer].view_request.is_none());
        assert!(!service.knows(approaching, source));
        assert_eq!(
            service.observers[&approaching]
                .view_request
                .as_ref()
                .unwrap()
                .entities,
            [neighbor]
        );

        for key in [remote, mover, approaching] {
            let view = object_view_read(&mut service, key, tick, x);
            service.accept_views_inner(&view, None).unwrap();
            assert!(!service.pending_for_actor(source));
            let wire = acknowledge(&mut service, key);
            if key == mover {
                let position = wire
                    .iter()
                    .filter_map(|bytes| PositionUpdate::decode(bytes).ok())
                    .find(|update| update.object_id == binding(3).actor.0)
                    .unwrap();
                assert_eq!(position.pack.position.origin[0], x);
            }
        }
        assert!(service.knows(approaching, neighbor));
    }
    stage(&mut service, approaching, 120, &[source.0], 4.);
    acknowledge(&mut service, approaching);
    assert!(service.knows(approaching, source));
}

#[test]
fn pk_status_updates_late_observer_create_flags_only_for_the_live_incarnation() {
    let mut service = VisibilityService::new(limits()).unwrap();
    let actor = EntityId(0x5000_0001);
    let mut entry = description(actor.0);
    Arc::make_mut(&mut entry).game.description_flags = 0x10;
    service
        .register_object(12, 1, 1, entry.clone(), vec![])
        .unwrap();
    assert_eq!(
        service.replace_player_pk_status(actor, 11, 4),
        Err(VisibilityServiceError::Stale)
    );
    // WorldObject_Networking.GetDescriptionFlags.
    for (status, expected) in [(4, 0x30), (64, 0x0200_0010), (32, 0x0020_0010), (2, 0x10)] {
        service.replace_player_pk_status(actor, 12, status).unwrap();
        let updated = service.registered_object_description(actor).unwrap();
        assert_eq!(updated.game.description_flags, expected);
        assert_eq!(entry.game.description_flags, 0x10);
    }
}

#[test]
fn public_lock_properties_use_the_targets_sequence_for_unlock_and_reset() {
    // GameMessagePublicUpdatePropertyBool.cs, 17 bytes, Bool.Locked = 3.
    let mut service = VisibilityService::new(limits()).unwrap();
    let id = EntityId(0x7000_1234);
    service
        .register_object(1, 1, 0, description(id.0), vec![])
        .unwrap();
    for (locked, sequence) in [(false, 0), (true, 1)] {
        let message = service.project_lock_change(id, locked).unwrap();
        assert_eq!(message.queue, 9);
        assert_eq!(
            message.bytes,
            [
                0xd2,
                2,
                0,
                0,
                sequence,
                0x34,
                0x12,
                0,
                0x70,
                3,
                0,
                0,
                0,
                u8::from(locked),
                0,
                0,
                0
            ]
        );
    }
}

#[test]
fn staff_name_reads_only_the_accepted_visible_blueprint() {
    let mut service = VisibilityService::new(limits()).unwrap();
    assert_eq!(service.registered_object_name(EntityId(2)), None);
    let mut object = (*description(2)).clone();
    object.game.name = "Drudge".into();
    service
        .register_object(1, 1, 0, Arc::new(object), vec![])
        .unwrap();
    assert_eq!(service.registered_object_name(EntityId(2)), Some("Drudge"));
    assert_eq!(service.registered_object_name(EntityId(3)), None);
}

#[test]
fn generated_blueprint_create_and_retirement_wait_for_observer_receipts() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service.bind(key(1), binding(1)).unwrap();
    let generated = EntityId(2);
    stage(&mut service, key(1), 0, &[generated.0], 1.);
    assert!(acknowledge(&mut service, key(1)).is_empty());
    assert!(!service.knows(key(1), generated));

    let blueprint = crate::visibility_assets::PreparedVisibilityObject {
        incarnation: 7,
        revision: 1,
        description: description(generated.0),
        children: vec![],
    };
    blueprint.register(&mut service, 1).unwrap();
    stage(&mut service, key(1), 1, &[generated.0], 1.);
    assert!(!service.knows(key(1), generated));
    assert!(service.observers[&key(1)].publication.is_some());
    let created = acknowledge(&mut service, key(1));
    assert_eq!(
        u32::from_le_bytes(created[0][..4].try_into().unwrap()),
        0xf745
    );
    assert!(service.knows(key(1), generated));

    service.retire_object(generated, 2).unwrap();
    assert_eq!(service.registered_object_name(generated), None);
    let budget = service.limits.retained_bytes;
    service.retained_bytes = budget;
    service.publish_retirement(key(1)).unwrap();
    assert!(service.knows(key(1), generated));
    assert_eq!(service.observers[&key(1)].retirements.len(), 1);
    assert!(service.observers[&key(1)].publication.is_none());
    service.retained_bytes = 0;
    service.publish_retirement(key(1)).unwrap();
    let deleted = acknowledge(&mut service, key(1));
    assert_eq!(
        deleted,
        vec![
            ObjectControl::Delete {
                object_id: generated.0,
                instance_sequence: 0,
            }
            .encode()
        ]
    );
    assert!(!service.knows(key(1), generated));
}
#[test]
fn incomplete_server_motion_discards_unpublished_snapshot_without_advancing_other_objects() {
    let mut service = VisibilityService::new(limits()).unwrap();
    let observer = key(1);
    service.bind(observer, binding(1)).unwrap();
    for id in [1, 2] {
        service
            .register_object(1, 1, 0, description(id), vec![])
            .unwrap();
    }
    stage(&mut service, observer, 1, &[2], 1.);
    acknowledge(&mut service, observer);
    let first_version = service.objects[&EntityId(1)].version;
    let first_position = service.objects[&EntityId(1)]
        .sequences
        .current(bace_replication::SequenceKind::ObjectPosition, 0);

    let correlation = service.next().unwrap();
    service.observers.get_mut(&observer).unwrap().query = Some(correlation);
    service
        .accept_visibility(VisibilityOutcome {
            correlation,
            result: Ok(VisibilitySnapshot {
                binding: binding(1),
                observer_epoch: 0,
                tick: 2,
                candidates: [2]
                    .map(|id| VisibilityCandidate {
                        entity: EntityId(id),
                        distance_squared: 1.,
                    })
                    .to_vec(),
            }),
        })
        .unwrap();
    let request = service
        .observers
        .get_mut(&observer)
        .unwrap()
        .view_request
        .take()
        .unwrap();
    service.observers.get_mut(&observer).unwrap().view_query = Some(request.correlation);
    let views = request
        .entities
        .iter()
        .map(|id| {
            (
                *id,
                Ok(AcceptedObjectView {
                    entity: *id,
                    cell: 0x1010_0001,
                    position: [2., 0., 0.],
                    velocity: [0.; 3],
                    heading_radians: 0.,
                    grounded: true,
                    epoch: 0,
                    held: false,
                    motion: if id.0 == 2 {
                        Err(ObjectViewRejection::MissingMotion)
                    } else {
                        Ok(None)
                    },
                }),
            )
        })
        .collect();
    service
        .accept_views_inner(
            &ObjectViewOutcome {
                correlation: request.correlation,
                result: Ok(ObjectViewSnapshot {
                    binding: binding(1),
                    observer_epoch: 0,
                    tick: 2,
                    views,
                }),
            },
            None,
        )
        .unwrap();
    assert!(service.observers[&observer].knowledge.pending().is_none());
    assert_eq!(service.objects[&EntityId(1)].version, first_version);
    assert_eq!(
        service.objects[&EntityId(1)]
            .sequences
            .current(bace_replication::SequenceKind::ObjectPosition, 0),
        first_position
    );
    stage(&mut service, observer, 3, &[2], 3.);
    acknowledge(&mut service, observer);
    assert!(service.observers[&observer].self_sent.is_some());
    assert!(service.knows(observer, EntityId(2)));
}
fn stage(service: &mut VisibilityService, key: SessionKey, tick: u64, ids: &[u32], x: f32) {
    let visibility = visibility_read(service, key, tick, ids);
    service.accept_visibility(visibility).unwrap();
    let views = object_view_read(service, key, tick, x);
    service.accept_views_inner(&views, None).unwrap();
}
fn visibility_read(
    service: &mut VisibilityService,
    key: SessionKey,
    tick: u64,
    ids: &[u32],
) -> VisibilityOutcome {
    let correlation = service.next().unwrap();
    let o = service.observers.get_mut(&key).unwrap();
    o.query = Some(correlation);
    VisibilityOutcome {
        correlation,
        result: Ok(VisibilitySnapshot {
            binding: o.binding,
            observer_epoch: 0,
            tick,
            candidates: ids
                .iter()
                .map(|id| VisibilityCandidate {
                    entity: EntityId(*id),
                    distance_squared: 1.,
                })
                .collect(),
        }),
    }
}
fn object_view_read(
    service: &mut VisibilityService,
    key: SessionKey,
    tick: u64,
    x: f32,
) -> ObjectViewOutcome {
    let o = service.observers.get_mut(&key).unwrap();
    let request = o.view_request.take().unwrap();
    o.view_query = Some(request.correlation);
    ObjectViewOutcome {
        correlation: request.correlation,
        result: Ok(ObjectViewSnapshot {
            binding: o.binding,
            observer_epoch: 0,
            tick,
            views: request
                .entities
                .iter()
                .map(|id| {
                    (
                        *id,
                        Ok(AcceptedObjectView {
                            entity: *id,
                            cell: 0x10100001,
                            position: [x, 0., 0.],
                            velocity: [0.; 3],
                            heading_radians: 0.,
                            grounded: true,
                            epoch: 0,
                            held: false,
                            motion: Ok(None),
                        }),
                    )
                })
                .collect(),
        }),
    }
}
fn acknowledge(service: &mut VisibilityService, key: SessionKey) -> Vec<Vec<u8>> {
    let mut output = Vec::new();
    while service.observers[&key].publication.is_some() {
        let correlation = service.next().unwrap();
        let p = service
            .observers
            .get_mut(&key)
            .unwrap()
            .publication
            .as_mut()
            .unwrap();
        output.extend(
            p.messages
                .front()
                .unwrap()
                .iter()
                .map(|(_, bytes)| bytes.clone()),
        );
        p.inflight = Some(correlation);
        assert!(service.reliable_admission(key, correlation, true).unwrap());
    }
    output
}
#[test]
fn late_visibility_read_after_newer_publication_is_discarded_without_reset() {
    let mut service = VisibilityService::new(limits()).unwrap();
    let observer = key(1);
    service.bind(observer, binding(1)).unwrap();
    service
        .register_object(1, 1, 0, description(2), vec![])
        .unwrap();
    stage(&mut service, observer, 10, &[2], 1.);
    acknowledge(&mut service, observer);
    assert!(service.knows(observer, EntityId(2)));

    let correlation = service.next().unwrap();
    service.observers.get_mut(&observer).unwrap().query = Some(correlation);
    service
        .accept_visibility(VisibilityOutcome {
            correlation,
            result: Ok(VisibilitySnapshot {
                binding: binding(1),
                observer_epoch: 0,
                tick: 9,
                candidates: vec![VisibilityCandidate {
                    entity: EntityId(2),
                    distance_squared: 1.,
                }],
            }),
        })
        .unwrap();
    let retained = &service.observers[&observer];
    assert!(retained.query.is_none());
    assert!(retained.view_request.is_none());
    assert!(retained.publication.is_none());
    assert!(retained.knowledge.pending().is_none());
    assert_eq!(retained.buffer.len(), 1);
    assert!(service.knows(observer, EntityId(2)));

    stage(&mut service, observer, 11, &[2], 2.);
    assert!(service.knows(observer, EntityId(2)));
    assert!(
        acknowledge(&mut service, observer)
            .iter()
            .all(|bytes| bytes.get(..4) != Some(&0xf745u32.to_le_bytes()))
    );
}
#[test]
fn reliable_receipts_gate_both_observers_and_position_uses_one_counter_owner() {
    let mut service = VisibilityService::new(limits()).unwrap();
    for id in [1, 2] {
        service.bind(key(id), binding(u32::from(id))).unwrap();
    }
    service
        .register_object(1, 1, 0, description(3), vec![])
        .unwrap();
    stage(&mut service, key(1), 0, &[3], 1.);
    stage(&mut service, key(2), 0, &[3], 1.);
    assert!(!service.knows(key(1), EntityId(3)));
    assert!(!service.knows(key(2), EntityId(3)));
    let first = acknowledge(&mut service, key(1));
    assert!(service.knows(key(1), EntityId(3)));
    assert!(!service.knows(key(2), EntityId(3)));
    assert_eq!(first, acknowledge(&mut service, key(2)));
    stage(&mut service, key(1), 1, &[3], 2.);
    stage(&mut service, key(2), 1, &[3], 2.);
    let first = acknowledge(&mut service, key(1));
    assert_eq!(first, acknowledge(&mut service, key(2)));
    let position = first
        .iter()
        .find_map(|bytes| PositionUpdate::decode(bytes).ok())
        .unwrap();
    assert_eq!(position.pack.position.origin, [2., 0., 0.]);
    assert_eq!(position.pack.position_sequence, 1);
}
#[test]
fn chunk_pressure_stale_generation_and_negative_receipt_retain_knowledge() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service.bind(key(1), binding(1)).unwrap();
    for id in 2..=5 {
        service
            .register_object(1, 1, 0, description(id), vec![])
            .unwrap();
    }
    stage(&mut service, key(1), 0, &[2, 3, 4, 5], 1.);
    let p = service
        .observers
        .get_mut(&key(1))
        .unwrap()
        .publication
        .as_mut()
        .unwrap();
    assert!(p.messages.len() > 1);
    p.inflight = Some(77);
    assert!(
        !service
            .reliable_admission(
                SessionKey {
                    id: 1,
                    generation: 2
                },
                77,
                true
            )
            .unwrap()
    );
    assert!(!service.reliable_admission(key(1), 78, true).unwrap());
    service.reliable_admission(key(1), 77, true).unwrap();
    assert!(!service.knows(key(1), EntityId(2)));
    let p = service
        .observers
        .get_mut(&key(1))
        .unwrap()
        .publication
        .as_mut()
        .unwrap();
    p.inflight = Some(79);
    assert_eq!(
        service.reliable_admission(key(1), 79, false),
        Err(VisibilityServiceError::Rejected)
    );
    assert!(!service.knows(key(1), EntityId(2)));
    assert!(service.pending());
    service.unbind(key(1));
    assert_eq!(service.retained_bytes, 0);
    assert!(!service.reliable_admission(key(1), 79, true).unwrap());
}
#[test]
fn incarnation_reuse_deletes_old_instance_before_fresh_create() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service.bind(key(1), binding(1)).unwrap();
    service
        .register_object(1, 1, 0, description(2), vec![])
        .unwrap();
    stage(&mut service, key(1), 0, &[2], 1.);
    acknowledge(&mut service, key(1));
    let mut second = (*description(2)).clone();
    second.physics.sequences.instance = 7;
    service
        .register_object(2, 1, 1, Arc::new(second), vec![])
        .unwrap();
    stage(&mut service, key(1), 1, &[2], 2.);
    let messages = acknowledge(&mut service, key(1));
    assert_eq!(
        messages[0],
        ObjectControl::Delete {
            object_id: 2,
            instance_sequence: 0
        }
        .encode()
    );
    assert_eq!(
        u32::from_le_bytes(messages[1][..4].try_into().unwrap()),
        0xf745
    );
    assert!(service.knows(key(1), EntityId(2)));
}
#[test]
fn reset_waits_for_existing_publication_then_removes_before_recreating() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service.bind(key(1), binding(1)).unwrap();
    service
        .register_object(1, 1, 0, description(2), vec![])
        .unwrap();
    stage(&mut service, key(1), 0, &[2], 1.);
    assert_eq!(
        service.reset_observer(key(1), 1),
        Err(VisibilityServiceError::Busy)
    );
    assert_eq!(service.observers[&key(1)].reset_requested, Some(1));
    acknowledge(&mut service, key(1));
    assert!(service.knows(key(1), EntityId(2)));
    service.reset_observer(key(1), 1).unwrap();
    assert!(service.knows(key(1), EntityId(2)));
    let messages = acknowledge(&mut service, key(1));
    assert_eq!(
        messages,
        vec![
            ObjectControl::Delete {
                object_id: 2,
                instance_sequence: 0
            }
            .encode()
        ]
    );
    assert!(!service.knows(key(1), EntityId(2)));
    service.reset_observer(key(1), 1).unwrap();
    assert!(service.observers[&key(1)].publication.is_none());
    stage(&mut service, key(1), 2, &[2], 2.);
    assert!(!service.knows(key(1), EntityId(2)));
    acknowledge(&mut service, key(1));
    assert!(service.knows(key(1), EntityId(2)));
}

mod equipment;
#[test]
fn durable_gear_replaces_public_children_and_keeps_private_objects_out() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service.bind(key(1), binding(1)).unwrap();
    service
        .register_object(1, 1, 0, description(2), vec![])
        .unwrap();
    stage(&mut service, key(1), 0, &[2], 1.);
    acknowledge(&mut service, key(1));
    let mut child = (*description(9)).clone();
    child.physics.options.parent = Some(PhysicsParent {
        object_id: 2,
        location: 1,
    });
    child.physics.options.movement = Some(PhysicsMovement::AnimationFrame(1));
    let update = crate::inventory_equipment_output::EquipmentVisibilityUpdate {
        actor: EntityId(2),
        operation: 10,
        before_revision: 0,
        after_revision: 1,
        incarnation: 1,
        instance_sequence: 0,
        model: description(2).model.clone(),
        children: vec![PhysicsChild {
            object_id: 9,
            location: 1,
        }],
        descriptions: vec![Arc::new(child)],
    };
    service.replace_equipment_blueprint(&update).unwrap();
    service.replace_equipment_blueprint(&update).unwrap();
    stage(&mut service, key(1), 1, &[2], 1.);
    let messages = acknowledge(&mut service, key(1));
    assert_eq!(
        u32::from_le_bytes(messages[0][..4].try_into().unwrap()),
        0xf745
    );
    assert_eq!(u32::from_le_bytes(messages[0][4..8].try_into().unwrap()), 9);
    let mut removal = update;
    removal.operation = 11;
    removal.before_revision = 1;
    removal.after_revision = 2;
    removal.children.clear();
    removal.descriptions.clear();
    service.replace_equipment_blueprint(&removal).unwrap();
    stage(&mut service, key(1), 2, &[2], 1.);
    let messages = acknowledge(&mut service, key(1));
    assert_eq!(
        messages[0],
        ObjectControl::Delete {
            object_id: 9,
            instance_sequence: 0
        }
        .encode()
    );
    removal.operation = 12;
    removal.before_revision = 2;
    removal.after_revision = 3;
    removal.descriptions = vec![description(10)];
    assert_eq!(
        service.replace_equipment_blueprint(&removal),
        Err(VisibilityServiceError::InvalidDescription)
    );
}
mod ammunition;
mod projectile_reuse;
pub(crate) mod projectiles;
mod self_view;

#[test]
fn binding_match_requires_exact_generation_and_character_for_each_observer() {
    let mut service = VisibilityService::new(limits()).unwrap();
    let current = [(key(1), binding(1)), (key(2), binding(2))];
    assert!(!service.bindings_match(current.into_iter()));
    for (key, binding) in current {
        service.bind(key, binding).unwrap();
    }
    assert!(service.bindings_match(current.into_iter()));
    assert!(!service.bindings_match([current[0]].into_iter()));
    let mut changed = current;
    changed[1].1.actor = EntityId(3);
    assert!(!service.bindings_match(changed.into_iter()));
    changed = current;
    changed[1].0.generation += 1;
    assert!(!service.bindings_match(changed.into_iter()));
}

#[test]
fn unchanged_views_advance_watermarks_and_sparse_changes_keep_their_target() {
    let mut service = VisibilityService::new(limits()).unwrap();
    for actor in [1, 4] {
        service.bind(key(actor), binding(actor.into())).unwrap();
    }
    for id in [2, 3] {
        service
            .register_object(1, 1, 0, description(id), vec![])
            .unwrap();
    }
    stage(&mut service, key(1), 10, &[2, 3], 1.);
    acknowledge(&mut service, key(1));
    let initial = service.objects[&EntityId(2)].version;
    stage(&mut service, key(1), 20, &[2, 3], 1.);
    assert!(acknowledge(&mut service, key(1)).is_empty());
    stage(&mut service, key(4), 15, &[2, 3], 9.);
    acknowledge(&mut service, key(4));
    for id in [2, 3] {
        let object = &service.objects[&EntityId(id)];
        assert_eq!((object.tick, object.version), (20, initial));
        assert_eq!(object.projection.as_ref().unwrap().view.position[0], 1.);
    }
    let visibility = visibility_read(&mut service, key(1), 21, &[2, 3]);
    service.accept_visibility(visibility).unwrap();
    let mut views = object_view_read(&mut service, key(1), 21, 1.);
    let row = views
        .result
        .as_mut()
        .unwrap()
        .views
        .iter_mut()
        .find(|(id, _)| *id == EntityId(3))
        .unwrap();
    row.1.as_mut().unwrap().position[0] = 3.;
    service.accept_views_inner(&views, None).unwrap();
    assert_eq!(service.objects[&EntityId(2)].version, initial);
    assert_eq!(service.objects[&EntityId(3)].version, initial + 1);
    let updates: Vec<_> = acknowledge(&mut service, key(1))
        .iter()
        .filter_map(|bytes| PositionUpdate::decode(bytes).ok())
        .map(|update| (update.object_id, update.pack.position.origin))
        .collect();
    assert_eq!(updates, [(3, [3., 0., 0.])]);
}

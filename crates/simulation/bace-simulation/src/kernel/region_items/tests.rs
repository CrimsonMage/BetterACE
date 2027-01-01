use super::*;
use bace_geometry::Vec3;
use bace_physics::{
    CollisionFace, CollisionPlane, CollisionShape, CollisionSphere, GdlePolygon, GeometryCell,
    GeometryRegion,
};
fn fixture() -> (Kernel, PreparedResidentRegion) {
    let geometry = Arc::new(
        GeometryRegion::prepare(vec![GeometryCell {
            id: 0x12340001,
            terrain: false,
            restriction: None,
            solids: vec![],
            static_primitives: vec![],
            boundary: vec![
                CollisionPlane {
                    normal: Vec3::new(1., 0., 0.),
                    distance: 0.,
                },
                CollisionPlane {
                    normal: Vec3::new(-1., 0., 0.),
                    distance: 24.,
                },
                CollisionPlane {
                    normal: Vec3::new(0., 1., 0.),
                    distance: 0.,
                },
                CollisionPlane {
                    normal: Vec3::new(0., -1., 0.),
                    distance: 24.,
                },
            ],
            faces: vec![CollisionFace {
                polygon: GdlePolygon::prepare(vec![
                    Vec3::new(0., 0., 0.),
                    Vec3::new(24., 0., 0.),
                    Vec3::new(24., 24., 0.),
                    Vec3::new(0., 24., 0.),
                ])
                .unwrap(),
                two_sided: false,
                object: None,
            }],
            portals: vec![],
        }])
        .unwrap(),
    );
    let mut kernel = Kernel::with_gameplay_limits(World::default(), 8, 8, 64).unwrap();
    kernel
        .configure_generators(
            Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1000,
            true,
        )
        .unwrap();
    let epoch = kernel.request_region(0x1234, false).unwrap();
    let item = InventoryItem {
        id: EntityId(100),
        revision: 7,
        template: 10,
        stack_key: 1,
        place: ItemPlace::World,
        stack: 1,
        maximum_stack: 1,
        unit_burden: 1,
        unit_value: 1,
        pack_slot: true,
        is_container: true,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 0,
        incompatible_wield: 0,
        wield_requirements_met: false,
        structure: None,
    };
    let mut child = item.clone();
    child.id = EntityId(101);
    child.is_container = false;
    child.pack_slot = false;
    child.place = ItemPlace::Contained {
        container: item.id,
        slot: 0,
        equipped: 0,
    };
    let items = PreparedWorldRegionItems {
        barriers: vec![],
        containers: vec![InventoryContainer {
            id: item.id,
            revision: 7,
            root_owner: None,
            slots: 10,
            pack_slots: 10,
            burden_limit: 100,
            accessible: true,
            open: false,
            generation: epoch,
        }],
        roots: vec![PreparedWorldRegionRoot {
            dwelling: false,
            entity: item.id,
            location: bace_gameplay_api::GeneratorLocation {
                cell: 0x12340001,
                origin: [10., 10., 0.],
                rotation: [0., 0., 0., 1.],
            },
            shape: Arc::new(
                CollisionShape::prepare(
                    vec![CollisionSphere {
                        center: Vec3::new(0., 0., 0.5),
                        radius: 0.5,
                    }],
                    0.1,
                    0.1,
                )
                .unwrap(),
            ),
            corpse: Some(PreparedWorldCorpse {
                state: bace_world::CorpseState {
                    operation: 55,
                    source: EntityId(5),
                    template: 10,
                    owner: Some(EntityId(5)),
                    items: vec![child.id],
                },
                expires_tick: 900,
                access: None,
            }),
        }],
        registries: vec![
            (item.id, EnchantmentRegistry::restore(8, 4, vec![]).unwrap()),
            (
                child.id,
                EnchantmentRegistry::restore(8, 3, vec![]).unwrap(),
            ),
        ],
        items: vec![item, child],
        constructed: vec![],
    };
    (
        kernel,
        PreparedResidentRegion {
            source_manifest: [1; 32],
            refresh: None,
            bindings: vec![],
            doors: vec![],
            door_switches: vec![],
            visibility: geometry
                .cell_ids()
                .filter(|id| id & 0xffff >= 0x100)
                .map(|id| bace_world::PreparedCellVisibility {
                    cell: bace_types::CellId(id),
                    seen_outside: false,
                    visible_cells: std::sync::Arc::from([]),
                })
                .collect(),
            region: PreparedGeneratorRegion {
                landblock: 0x1234,
                epoch,
                revision: 1,
                geometry,
                roots: vec![],
                containers: vec![],
                definitions: vec![],
                templates: vec![],
                creatures: vec![],
            },
            items,
            dungeon: true,
            keep_alive: 0,
        },
    )
}
#[test]
fn restores_complete_tree_registry_and_original_corpse_deadline_atomically() {
    let (mut k, input) = fixture();
    assert!(k.admit_resident_region_complete(input).is_ok());
    assert!(k.world.is_anchor(EntityId(100)));
    assert_eq!(k.world.corpse(EntityId(100)).unwrap().operation, 55);
    assert_eq!(k.inventory.item(EntityId(101)).unwrap().revision, 7);
    assert_eq!(k.magic.registry(EntityId(100)).unwrap().revision(), 4);
    assert_eq!(k.corpse_expiry.deadlines[&EntityId(100)].tick, 900);
    assert_eq!(
        k.region_residency.state(0x1234).unwrap().phase,
        crate::RegionPhase::Active
    );
}
#[test]
fn invalid_authored_door_rejects_before_region_root_and_item_adoption() {
    let (mut kernel, mut input) = fixture();
    let shape = input.items.roots[0].shape.clone();
    let location = bace_gameplay_api::GeneratorLocation {
        cell: 0x12340001,
        origin: [17., 17., 0.],
        rotation: [0., 0., 0., 1.],
    };
    let invalid = EntityId(0);
    input.region.roots.push(crate::PreparedGeneratorRoot {
        chest: None,
        script: None,
        entity: invalid,
        location,
        shape,
        authored_static: false,
        authored_ethereal: false,
        portal: None,
        creature: None,
        loadout: None,
    });
    input.doors.push((invalid, linked_door(location.cell)));
    assert!(kernel.admit_resident_region_complete(input).is_err());
    assert!(kernel.world.body(invalid).is_err());
    assert!(kernel.world.door(invalid).is_none());
    assert!(kernel.inventory.item(EntityId(100)).is_none());
    assert_eq!(
        kernel.region_residency.state(0x1234).unwrap().phase,
        crate::RegionPhase::Preparing
    );
}

fn linked_door(cell: u32) -> crate::PreparedDoor {
    crate::PreparedDoor {
        collider: bace_world::DoorCollider {
            cell: bace_types::CellId(cell),
            position: Vec3::new(17., 17., 0.),
            bounds: bace_geometry::Aabb::new(Vec3::new(16.5, 16.5, 0.), Vec3::new(17.5, 17.5, 2.))
                .unwrap(),
            solid: true,
        },
        style: 0x3d,
        initially_open: false,
        initially_locked: false,
        lock_code: None,
        reset_interval_ticks: None,
        use_radius: 0.,
        open: crate::PreparedDoorAnimation {
            duration_ticks: 1,
            hooks: vec![crate::PreparedDoorHook {
                offset_ticks: 1,
                ethereal: true,
            }],
        },
        close: crate::PreparedDoorAnimation {
            duration_ticks: 1,
            hooks: vec![crate::PreparedDoorHook {
                offset_ticks: 1,
                ethereal: false,
            }],
        },
    }
}

#[test]
fn verified_ethereal_switch_is_usable_with_no_dynamic_obstruction() {
    // GDLE WeeniePhysics::FindObjCollisions and ACE PhysicsObj.FindObjCollisions
    // skip Ethereal plus IgnoreCollisions. Both kinds still need a usable body.
    let (mut kernel, mut input) = fixture();
    let shape = input.items.roots[0].shape.clone();
    input.items = PreparedWorldRegionItems::default();
    let cell = bace_types::CellId(0x1234_0001);
    let lever = EntityId(200);
    let button = EntityId(201);
    let door = EntityId(202);
    for (entity, origin, authored_ethereal) in [
        (lever, [5., 5., 0.], true),
        (button, [8., 5., 0.], false),
        (door, [17., 17., 0.], false),
    ] {
        input.region.roots.push(crate::PreparedGeneratorRoot {
            chest: None,
            script: None,
            entity,
            location: bace_gameplay_api::GeneratorLocation {
                cell: cell.0,
                origin,
                rotation: [0., 0., 0., 1.],
            },
            shape: shape.clone(),
            authored_static: false,
            authored_ethereal,
            portal: None,
            creature: None,
            loadout: None,
        });
    }
    input.doors.push((door, linked_door(cell.0)));
    input.door_switches = [lever, button]
        .into_iter()
        .map(|entity| crate::PreparedDoorSwitch {
            entity,
            target: door,
            cell,
            use_radius: 2.5,
            reset_ticks: 0,
            animation: None,
        })
        .collect();
    assert!(kernel.admit_resident_region_complete(input).is_ok());
    assert!(kernel.world.is_anchor(lever));
    assert!(!kernel.world.is_anchor(button));
    let occupant = |at| {
        let body = bace_physics::Body::spawn_geometry(
            kernel.world.geometry().unwrap(),
            bace_physics::GeometrySpawn {
                cell: cell.0,
                position: kernel.world.body(at).unwrap().accepted().position(),
                shape: shape.clone(),
                capabilities: bace_motion::Capabilities {
                    speed: 1.,
                    jump_impulse: 0.,
                },
                heading: 0.,
                maximum_turn_rate: 0.,
            },
        )
        .unwrap();
        bace_entity::Actor {
            id: EntityId(203),
            cell,
            body,
        }
    };
    let player = occupant(lever);
    assert!(matches!(
        kernel.world.validate_actor(&occupant(button)),
        Err(bace_world::WorldError::ActorOverlap(id)) if id == button
    ));
    kernel.world.insert(player).unwrap();
    let context = bace_gameplay_api::ActionContext {
        session: bace_gameplay_api::SessionId(1),
        account: bace_types::AccountId(1),
        actor: EntityId(203),
        sequence: 1,
    };
    assert!(matches!(
        kernel.doors.begin_use(context, lever, &mut kernel.world, 1),
        Ok(Some(bace_gameplay_api::DoorChange::Motion { door: target, open: true, direct_front_open: false, .. }))
            if target == door
    ));
}
#[test]
fn occupied_region_refresh_adds_and_removes_plain_authored_visibility() {
    let (mut k, initial) = fixture();
    assert!(k.admit_resident_region_complete(initial).is_ok());
    let (_, mut addition) = fixture();
    let shape = addition.items.roots[0].shape.clone();
    addition.items = PreparedWorldRegionItems::default();
    addition.source_manifest = [2; 32];
    addition.region.revision = 2;
    addition.region.roots.push(crate::PreparedGeneratorRoot {
        chest: None,
        script: None,
        entity: EntityId(200),
        location: bace_gameplay_api::GeneratorLocation {
            cell: 0x12340001,
            origin: [17., 17., 0.],
            rotation: [0., 0., 0., 1.],
        },
        shape,
        authored_static: false,
        authored_ethereal: false,
        portal: None,
        creature: None,
        loadout: None,
    });
    addition.refresh = Some(ResidentRegionRefresh {
        expected_epoch: 1,
        expected_revision: 1,
        expected_manifest: [1; 32],
        remove_roots: vec![],
    });
    assert!(k.refresh_resident_region_content(addition).is_ok());
    let mut visible = Vec::new();
    k.world
        .visibility_candidates(EntityId(100), &mut visible, 16)
        .unwrap();
    assert!(
        visible
            .iter()
            .any(|candidate| candidate.entity == EntityId(200))
    );
    assert!(k.inventory.item(EntityId(101)).is_some());
    assert_eq!(k.region_content_heads[&0x1234], (1, 2, [2; 32]));

    let (_, mut removal) = fixture();
    removal.items = PreparedWorldRegionItems::default();
    removal.source_manifest = [3; 32];
    removal.region.revision = 3;
    removal.refresh = Some(ResidentRegionRefresh {
        expected_epoch: 1,
        expected_revision: 2,
        expected_manifest: [2; 32],
        remove_roots: vec![EntityId(200)],
    });
    assert!(k.refresh_resident_region_content(removal).is_ok());
    k.world
        .visibility_candidates(EntityId(100), &mut visible, 16)
        .unwrap();
    assert!(
        !visible
            .iter()
            .any(|candidate| candidate.entity == EntityId(200))
    );
    assert!(k.inventory.item(EntityId(101)).is_some());
    assert_eq!(k.region_content_heads[&0x1234], (1, 3, [3; 32]));
}
#[test]
fn rejected_refresh_preserves_durable_region_tree_for_shutdown_checkpoint() {
    let (mut k, initial) = fixture();
    assert!(k.admit_resident_region_complete(initial).is_ok());
    let (_, mut stale) = fixture();
    stale.items = PreparedWorldRegionItems::default();
    stale.source_manifest = [2; 32];
    stale.region.revision = 2;
    stale.refresh = Some(ResidentRegionRefresh {
        expected_epoch: 1,
        expected_revision: 99,
        expected_manifest: [1; 32],
        remove_roots: vec![EntityId(100)],
    });
    assert!(k.refresh_resident_region_content(stale).is_err());
    assert!(k.inventory.item(EntityId(100)).is_some());
    assert!(k.inventory.item(EntityId(101)).is_some());
    k.region_residency.begin_drain();
    k.region_residency.advance(k.tick).unwrap();
    k.step_region_unloads();
    let ticket = k
        .take_region_unload_proposal()
        .expect("durable region checkpoint");
    assert_eq!(ticket.landblock, 0x1234);
    assert!(
        ticket
            .items
            .iter()
            .any(|item| item.item.id == EntityId(100))
    );
    assert!(
        ticket
            .items
            .iter()
            .any(|item| item.item.id == EntityId(101))
    );
}
#[test]
fn bad_forest_returns_all_inputs_without_geometry_or_partial_owner_state() {
    let (mut k, mut input) = fixture();
    input.items.items[1].place = ItemPlace::Contained {
        container: EntityId(999),
        slot: 0,
        equipped: 0,
    };
    let (_, returned) = k.admit_resident_region_complete(input).err().unwrap();
    assert_eq!(returned.items.items.len(), 2);
    assert_eq!(returned.items.registries.len(), 2);
    assert!(k.world.geometry().is_none());
    assert!(k.inventory.item(EntityId(100)).is_none());
    assert!(k.magic.registry(EntityId(100)).is_none());
    assert!(k.corpse_expiry.deadlines.is_empty());
    assert_eq!(
        k.region_residency.state(0x1234).unwrap().phase,
        crate::RegionPhase::Preparing
    );
}
#[test]
fn mismatched_registry_capacity_and_corpse_contents_cannot_partially_admit() {
    let (mut k, mut input) = fixture();
    input.items.roots[0]
        .corpse
        .as_mut()
        .unwrap()
        .state
        .items
        .clear();
    assert!(k.admit_resident_region_complete(input).is_err());
    assert!(!k.world.contains_identity(EntityId(100)));
    let (_, mut input) = fixture();
    input.items.registries[1].0 = EntityId(100);
    assert!(k.admit_resident_region_complete(input).is_err());
    assert!(!k.inventory.has_state());
}

fn chest_fixture() -> (Kernel, EntityId, EntityId, EntityId) {
    chest_with_quest(None)
}
fn chest_with_quest(quest: Option<&str>) -> (Kernel, EntityId, EntityId, EntityId) {
    let (mut kernel, mut input) = fixture();
    let chest = EntityId(203);
    let actor = EntityId(204);
    let far = EntityId(205);
    let mut container = input.items.containers[0];
    container.id = chest;
    input.region.containers.push(container);
    for (entity, x) in [(chest, 4.), (actor, 5.5), (far, 17.), (EntityId(206), 2.5)] {
        input.region.roots.push(crate::PreparedGeneratorRoot {
            entity,
            script: None,
            location: bace_gameplay_api::GeneratorLocation {
                cell: 0x12340001,
                origin: [x, 4., 0.],
                rotation: [0., 0., 0., 1.],
            },
            shape: input.items.roots[0].shape.clone(),
            chest: (entity == chest).then(|| crate::PreparedChest {
                code: Some("pathwardenchestkey".into()),
                reset_ticks: 3600,
                regen_on_close: false,
                quest: quest.map(Arc::from),
                quest_emotes: false,
                has_motion: true,
                use_radius: 1.,
                locked: true,
            }),
            authored_static: false,
            authored_ethereal: false,
            portal: None,
            creature: None,
            loadout: None,
        });
    }
    assert!(kernel.admit_resident_region_complete(input).is_ok());
    assert!(!kernel.region_plain_roots[&0x1234].contains(&chest));
    assert!(kernel.chests.lock_state(far).is_none());
    assert!(kernel.chests.in_range(&kernel.world, actor, chest));
    assert!(!kernel.chests.in_range(&kernel.world, far, chest));
    (kernel, chest, actor, far)
}

#[test]
fn chest_unlock_pins_admitted_root_until_exact_completion() {
    let (mut kernel, chest, actor, _) = chest_fixture();
    assert!(kernel.chests.reserve_unlock(chest, 25));
    assert!(!kernel.chests.reserve_unlock(chest, 26));
    kernel.chests.finish_unlock(chest, 26, Some(actor), 21);
    assert!(kernel.chests.holds_unlock(chest, 25));
    assert!(kernel.chests.lock_state(chest).unwrap().locked);
    kernel.chests.finish_unlock(chest, 25, None, 22);
    assert!(kernel.chests.lock_state(chest).unwrap().locked);
    assert!(kernel.chests.reserve_unlock(chest, 27));
    kernel.region_residency.advance(10000).unwrap();
    kernel.region_residency.advance(10150).unwrap();
    kernel.step_region_unloads();
    assert_eq!(
        kernel.region_unload_blocked(0x1234),
        Some(crate::ResidencyError::Busy)
    );
    assert!(kernel.world.body(chest).is_ok());
    assert!(!kernel.chests.in_range(&kernel.world, actor, chest));
    kernel.chests.finish_unlock(chest, 27, Some(actor), 23);
    let lock = kernel.chests.lock_state(chest).unwrap();
    assert!(!lock.locked && !lock.open);
    assert!(kernel.chests.begin_drain(0x1234));
    kernel.chests.retire_region(0x1234);
    assert!(kernel.chests.lock_state(chest).is_none());
}

fn chest_visitor(k: &mut Kernel, actor: EntityId) -> ActionContext {
    use bace_character::{CharacterProgression, ProgressionTables, RankTable};
    use bace_gameplay_api::{CharacterUi, SessionId};
    let binding = CharacterBinding {
        actor,
        session: SessionId(u64::from(actor.0)),
        account: bace_types::AccountId(u64::from(actor.0)),
    };
    let rank = RankTable::new(&[0, 10]).unwrap();
    let character = CharacterProgression::new(
        &[],
        Arc::new(ProgressionTables {
            attributes: rank.clone(),
            vitals: rank.clone(),
            trained_skills: rank.clone(),
            specialized_skills: rank,
        }),
        0,
        0,
    )
    .unwrap();
    k.register_character(binding, character).unwrap();
    k.register_character_ui(
        binding,
        crate::OwnedUiState {
            state: CharacterUi::default(),
            known_spells: vec![],
            component_templates: vec![],
            entered: true,
        },
    )
    .map_err(|e| e.0)
    .unwrap();
    k.register_inventory_container(InventoryContainer {
        id: actor,
        revision: 1,
        root_owner: Some(actor),
        slots: 10,
        pack_slots: 2,
        burden_limit: 100,
        accessible: true,
        open: false,
        generation: 1,
    })
    .unwrap();
    ActionContext {
        actor,
        account: binding.account,
        session: binding.session,
        sequence: 1,
    }
}

#[test]
fn chest_exclusive_window_withdrawal_replay_and_relock() {
    use bace_gameplay_api::InventoryRequest;
    use bace_gameplay_api::{DoorChange as D, DoorRejection};
    use bace_inventory::InventoryAuthority;
    let (mut k, chest, actor, far) = chest_fixture();
    let mut user = chest_visitor(&mut k, actor);
    let mut other = chest_visitor(&mut k, EntityId(206));
    let distant = chest_visitor(&mut k, far);
    let mut loot = k.inventory.item(EntityId(101)).unwrap().clone();
    loot.id = EntityId(0x8000_0001);
    loot.revision = 1;
    loot.place = ItemPlace::Contained {
        container: chest,
        slot: 0,
        equipped: 0,
    };
    k.inventory
        .register_generated(std::slice::from_ref(&loot), &[])
        .unwrap();
    k.use_chest(user, chest, false);
    assert_eq!(
        k.take_door_outcome().unwrap().result,
        Ok(D::Locked { door: chest })
    );
    assert!(k.chests.reserve_unlock(chest, 5));
    k.chests.finish_unlock(chest, 5, Some(user.actor), k.tick);
    k.use_chest(distant, chest, false);
    assert_eq!(
        k.take_door_outcome().unwrap().result,
        Err(DoorRejection::OutOfRange)
    );
    k.tick += 299;
    k.use_chest(other, chest, false);
    assert_eq!(k.take_door_outcome().unwrap().result, Ok(D::ChestInUse));
    k.tick += 1;
    other.sequence += 1;
    k.use_chest(other, chest, false);
    let open = Ok(D::ChestView {
        chest,
        open: true,
        quest_stamped: false,
        close_only: false,
    });
    assert_eq!(k.take_door_outcome().unwrap().result, open);
    user.sequence += 1;
    k.use_chest(user, chest, false);
    assert_eq!(k.take_door_outcome().unwrap().result, Ok(D::ChestInUse));
    let request = InventoryRequest::Move {
        item: loot.id,
        container: other.actor,
        placement: 0,
    };
    assert!(
        k.inspect_inventory_live(
            user,
            InventoryRequest::Move {
                item: loot.id,
                container: user.actor,
                placement: 0
            }
        )
        .is_err()
    );
    let evidence = k.inspect_inventory_live(other, request).unwrap();
    assert_eq!(evidence.rows, [loot.clone()]);
    let mut auth = InventoryAuthority {
        actor: other.actor,
        busy: false,
        in_range: true,
        clear_path: true,
        geometry_ready: true,
        drop_validated: false,
        source_view: Some(k.inventory.container(chest).unwrap().generation),
        destination_view: None,
        new_item: None,
    };
    other.sequence += 1;
    k.use_chest(other, chest, true);
    let close = Ok(D::ChestView {
        chest,
        open: false,
        quest_stamped: false,
        close_only: true,
    });
    assert_eq!(k.take_door_outcome().unwrap().result, close);
    assert!(k.inspect_inventory_live(other, request).is_err());
    other.sequence += 1;
    k.use_chest(other, chest, false);
    assert_eq!(k.take_door_outcome().unwrap().result, open);
    assert!(
        k.inventory
            .apply_live_pickup(request, auth, None, chest, &evidence.rows)
            .is_err()
    );
    auth.source_view = Some(k.inventory.container(chest).unwrap().generation);
    let op = k
        .inventory
        .apply_live_pickup(request, auth, None, chest, &evidence.rows)
        .unwrap();
    assert_eq!(k.inventory.generated_changes(op).unwrap(), [loot.id]);
    assert!(k.inventory.reserved(chest));
    other.sequence += 1;
    k.use_chest(other, chest, true);
    assert!(!k.chests.permits(other, chest, k.tick));
    k.poll_chests();
    assert!(k.take_door_outcome().is_none());
    k.inventory.claim(op).unwrap();
    k.inventory
        .confirm(&crate::InventoryReceipt {
            operation: op,
            revisions: vec![(loot.id, 2)],
        })
        .unwrap();
    k.inventory.adopt_generated_durability(&[loot.id]);
    k.poll_chests();
    assert_eq!(k.take_door_outcome().unwrap().result, close);
    assert!(k.inventory.owned(other.actor, loot.id));
    user.sequence += 1;
    k.use_chest(user, chest, false);
    assert_eq!(k.take_door_outcome().unwrap().result, open);
    k.tick += 3600;
    k.poll_chests();
    assert_eq!(k.take_door_outcome().unwrap().result, close);
    assert!(k.chests.lock_state(chest).unwrap().locked);
    assert!(!k.inventory.container(chest).unwrap().open);
    assert_eq!(
        std::iter::from_fn(|| k.take_door_event())
            .filter_map(|e| e.locked)
            .collect::<Vec<_>>(),
        [true]
    );
}

#[test]
fn door_talk_uses_accepted_side_at_open_and_never_the_opener_heading() {
    // ACE WorldObject.GetRelativeDir evaluates the door's heading (+Y here).
    for (x, y, front) in [(17., 18.5, true), (18.5, 17., true), (17., 15.5, false)] {
        let (mut k, mut input) = fixture();
        let shape = input.items.roots[0].shape.clone();
        input.items = PreparedWorldRegionItems::default();
        let door = EntityId(202);
        let actor = EntityId(203);
        let cell = 0x1234_0001;
        for (entity, origin) in [(door, [17., 17., 0.]), (actor, [x, y, 0.])] {
            input.region.roots.push(crate::PreparedGeneratorRoot {
                entity,
                script: None,
                chest: None,
                location: bace_gameplay_api::GeneratorLocation {
                    cell,
                    origin,
                    rotation: [0., 0., 0., 1.],
                },
                shape: shape.clone(),
                authored_static: false,
                authored_ethereal: false,
                portal: None,
                creature: None,
                loadout: None,
            });
        }
        let mut prepared = linked_door(cell);
        prepared.use_radius = 2.;
        input.doors.push((door, prepared));
        assert!(k.admit_resident_region_complete(input).is_ok());
        let result = k.doors.apply(actor, door, &k.world, 10).unwrap();
        assert!(
            matches!(result,bace_gameplay_api::DoorChange::Motion{
            open:true,direct_front_open,..} if direct_front_open==front),
            "{result:?}"
        );
    }
}

#[test]
fn chest_compound_activation_generates_only_on_successful_open() {
    use bace_gameplay_api::DoorChange;
    let (mut k, chest, actor, _) = chest_fixture();
    let mut user = chest_visitor(&mut k, actor);
    let mut def = crate::kernel::generator_mixed::tests::definition::definition();
    def.identity.entity = chest;
    def.location.cell = 0x12340001;
    def.initial_count = 0;
    def.activation_response = 0x10010;
    def.kind = bace_gameplay_api::GeneratorKind::Chest;
    def.profiles[0].where_create = 8;
    k.register_generator(Arc::new(def)).unwrap();
    k.use_chest(user, chest, false);
    assert_eq!(
        k.take_door_outcome().unwrap().result,
        Ok(DoorChange::Locked { door: chest })
    );
    assert_eq!(k.generators.machines[&chest].pending(), 0);
    assert!(k.chests.reserve_unlock(chest, 5));
    k.chests.finish_unlock(chest, 5, Some(user.actor), k.tick);
    user.sequence += 1;
    k.use_chest(user, chest, false);
    assert!(matches!(
        k.take_door_outcome().unwrap().result,
        Ok(DoorChange::ChestView { open: true, .. })
    ));
    assert_eq!(k.generators.machines[&chest].pending(), 1);
    user.sequence += 1;
    k.use_chest(user, chest, true);
    assert!(matches!(
        k.take_door_outcome().unwrap().result,
        Ok(DoorChange::ChestView { open: false, .. })
    ));
    assert_eq!(k.generators.machines[&chest].pending(), 1);
}

mod chest_quests;

use super::*;
#[path = "definition.rs"]
pub(in crate::kernel) mod definition;
#[path = "fixture.rs"]
mod fixture;
#[path = "kill_tests.rs"]
mod kill_tests;
#[path = "placement_tests.rs"]
mod placement_tests;
#[path = "profile.rs"]
mod profile;
#[path = "reservation_tests.rs"]
mod reservation_tests;
use crate::{GeneratedNpcTemplate, PreparedNpcLoadout};
use bace_types::EntityId;
use std::sync::Arc;
fn setup() -> (Kernel, GeneratorSpawnKey, Arc<bace_physics::CollisionShape>) {
    setup_with_births(false)
}
fn setup_with_births(
    production: bool,
) -> (Kernel, GeneratorSpawnKey, Arc<bace_physics::CollisionShape>) {
    setup_destination(production, 66)
}
fn setup_destination(
    production: bool,
    flags: u32,
) -> (Kernel, GeneratorSpawnKey, Arc<bace_physics::CollisionShape>) {
    let (_, world, blueprint, geometry, _) = fixture::physical_fixture();
    let shape = geometry.shape.clone();
    let mut k = Kernel::new(world, 16).unwrap();
    if production {
        k.require_prepared_generator_births().unwrap();
    }
    k.configure_generators(
        Arc::new(bace_random::RandomRoot::new([8; 32], 1).unwrap()),
        1000,
        true,
    )
    .unwrap();
    let mut def = definition::definition();
    def.location.cell = 0x12340100;
    def.location.origin = [10., 10., 0.];
    def.profiles[0].where_create = flags;
    def.radius = 5.;
    def.profiles[0].weenie_class_id = 999;
    k.register_generator(Arc::new(def)).unwrap();
    let source = bace_content::WeenieV1 {
        schema_version: 1,
        weenie_id: 200,
        class_name: "mixed_creature".into(),
        weenie_type: 10,
        last_modified: None,
        properties: Default::default(),
    };
    let template = GeneratedNpcTemplate {
        script: None,
        combat_assets: None,
        death_motions: vec![],
        physical_motions: profile::motion_assets().0,
        locomotion_styles: profile::motion_assets().1,
        requires_equipment: false,
        resources: [bace_entity::VitalPool {
            current: 10,
            maximum: 10,
        }; 2],
        missile_timings: vec![],
        missile_timing_errors: vec![],
        blueprint,
        geometry,
        physical: Some(profile::profile()),
        loot: None,
        ace_loot: Some(crate::pve::AceCreatureLootPolicy {
            source: Arc::new(source),
            initial_items: vec![],
            initial_parents: vec![],
            initial_ids: vec![],
            treasure: None,
            templates: Arc::new(BTreeMap::new()),
            profile_id: 1,
            profile_revision: [1; 32],
            content_generation: [1; 32],
            rare: None,
            rare_profile_revision: None,
            creature_level: 1,
        }),
    };
    k.register_generated_npc_template(1, 200, template).unwrap();
    k.supply_generator_id(EntityId(0x8000_0000 | 100)).unwrap();
    k.step().unwrap();
    let request = k.take_generator_request().unwrap();
    k.supply_generator_request_ids(
        request.intent.key,
        1,
        &[EntityId(0x8000_0000 | 101), EntityId(0x8000_0000 | 102)],
    )
    .unwrap();
    (k, request.intent.key, shape)
}
fn container(actor: EntityId) -> InventoryContainer {
    InventoryContainer {
        id: actor,
        revision: 1,
        root_owner: None,
        slots: 10,
        pack_slots: 2,
        burden_limit: 10000,
        accessible: true,
        open: true,
        generation: 1,
    }
}
fn npc(actor: u32) -> Root {
    Root::Creature {
        root: EntityId(0x8000_0000 | actor),
        template: 200,
        loadout: Box::new(PreparedNpcLoadout {
            combat_assets: None,
            death_motions: vec![],
            physical_motions: profile::motion_assets().0,
            locomotion_styles: profile::motion_assets().1,
            items: vec![],
            containers: vec![container(EntityId(0x8000_0000 | actor))],
            profile: profile::profile(),
            death_items: vec![],
            death_parents: vec![],
            death_ids: vec![],
            enchantments: vec![],
        }),
    }
}
fn item(id: u32, shape: Arc<bace_physics::CollisionShape>) -> Root {
    Root::Item {
        root: EntityId(0x8000_0000 | id),
        items: vec![InventoryItem {
            id: EntityId(0x8000_0000 | id),
            structure: None,
            revision: 1,
            template: 300,
            stack_key: 1,
            place: ItemPlace::World,
            stack: 1,
            maximum_stack: 1,
            unit_burden: 0,
            unit_value: 0,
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
        }],
        containers: vec![],
        shape,
    }
}
#[test]
fn mixed_two_creatures_and_item_share_receipt_but_have_distinct_death_contexts() {
    let (mut k, key, shape) = setup();
    let receipt = k
        .admit_generated_mixed_trees(key, vec![npc(100), item(101, shape), npc(102)])
        .unwrap();
    assert_eq!(
        receipt.roots,
        vec![
            EntityId(0x8000_0000 | 100),
            EntityId(0x8000_0000 | 101),
            EntityId(0x8000_0000 | 102)
        ]
    );
    assert_eq!(receipt.entities.len(), 3);
    assert!(receipt.failed_roots.is_empty());
    assert!(k.world.combatant(EntityId(0x8000_0000 | 100)).is_some());
    assert!(k.world.combatant(EntityId(0x8000_0000 | 102)).is_some());
    assert!(k.inventory.item(EntityId(0x8000_0000 | 101)).is_some());
    assert!(!k.generators.requests.contains_key(&key));
    assert!(k.generators.machines[&key.generator.entity].owns_member(EntityId(0x8000_0000 | 100)));
}
#[test]
fn invalid_later_creature_rolls_back_bodies_combat_and_loot_without_acknowledgment() {
    let (mut k, key, shape) = setup();
    let mut invalid = k.generators.templates[&(1, 200)].clone();
    invalid.blueprint.think_interval = 0;
    k.register_generated_npc_template(1, 201, invalid).unwrap();
    let mut second = npc(101);
    let Root::Creature { template, .. } = &mut second else {
        panic!("fixture creature");
    };
    *template = 201;
    let roots = vec![npc(100), second, item(102, shape)];
    assert_eq!(
        k.admit_generated_mixed_trees(key, roots.clone()),
        Err(G::Invalid)
    );
    for id in [100, 101, 102] {
        assert!(!k.world.contains_identity(EntityId(0x8000_0000 | id)));
        assert!(k.inventory.item(EntityId(0x8000_0000 | id)).is_none());
        assert!(
            k.population
                .generated_origin(EntityId(0x8000_0000 | id))
                .is_none()
        );
    }
    assert!(k.generators.requests.contains_key(&key));
    assert!(!k.generators.machines[&key.generator.entity].owns_member(EntityId(0x8000_0000 | 100)));
    // Reusing the same exact event succeeds: no failed-attempt loot context,
    // physical actor or inventory graph was left behind.
    k.generators
        .templates
        .get_mut(&(1, 201))
        .unwrap()
        .blueprint
        .think_interval = 1;
    assert_eq!(
        k.admit_generated_mixed_trees(key, roots)
            .unwrap()
            .roots
            .len(),
        3
    );
}
#[test]
fn permanent_item_placement_failure_keeps_other_source_ordered_roots() {
    let (mut k, key, shape) = setup();
    let large = Arc::new(
        bace_physics::CollisionShape::prepare(
            vec![bace_physics::CollisionSphere {
                center: bace_geometry::Vec3::new(0., 0., 100.),
                radius: 100.,
            }],
            0.1,
            0.1,
        )
        .unwrap(),
    );
    let result = k
        .admit_generated_mixed_trees(key, vec![npc(100), item(101, large), item(102, shape)])
        .unwrap();
    assert_eq!(result.failed_roots, vec![EntityId(0x80000065)]);
    assert_eq!(
        result.roots,
        vec![EntityId(0x80000064), EntityId(0x80000066)]
    );
    assert!(!k.world.contains_identity(EntityId(0x80000065)));
    assert!(k.world.combatant(EntityId(0x80000064)).is_some());
    assert!(k.inventory.item(EntityId(0x80000066)).is_some());
}
#[test]
fn source_vendor_passivity_prevents_target_acquisition_without_changing_other_owners() {
    for line in include_str!("../../../tests/fixtures/creature_combat_ai.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let values: Vec<u32> = line.split('|').map(|v| v.parse().unwrap()).collect();
        let (mut k, key, shape) = setup();
        let source = Arc::make_mut(
            &mut k
                .generators
                .templates
                .get_mut(&(1, 200))
                .unwrap()
                .ace_loot
                .as_mut()
                .unwrap()
                .source,
        );
        source.weenie_type = 12;
        source.properties.bools.push(bace_content::Property {
            id: 19,
            value: values[0] != 0,
        });
        source.properties.ints.push(bace_content::Property {
            id: 68,
            value: values[1] as i32,
        });
        k.admit_generated_mixed_trees(
            key,
            vec![npc(100), item(101, shape.clone()), item(102, shape.clone())],
        )
        .unwrap();
        let cell = bace_types::CellId(0x12340100);
        let body = k
            .world
            .prepare_geometry_body(bace_physics::GeometrySpawn {
                cell: cell.0,
                position: bace_geometry::Vec3::new(2., 2., 0.),
                shape,
                capabilities: bace_motion::Capabilities {
                    speed: 0.,
                    jump_impulse: 0.,
                },
                heading: 0.,
                maximum_turn_rate: 0.,
            })
            .unwrap();
        k.world
            .insert(bace_entity::Actor {
                id: EntityId(50),
                cell,
                body,
            })
            .unwrap();
        k.world
            .register_combatant(
                EntityId(50),
                bace_entity::Combatant::new(bace_entity::CombatantProfile {
                    maximum_health: 100,
                    melee_damage: 1,
                    melee_range: 1.,
                    attack_duration: 1.,
                    strike_offsets: vec![0.5],
                    player: true,
                })
                .unwrap(),
            )
            .unwrap();
        for _ in 0..5 {
            k.world.tick().unwrap();
        }
        k.population
            .think(&mut k.world, &mut k.combat, 100, |_| false);
        let target = k
            .population
            .magic_targets()
            .find(|(actor, _)| *actor == EntityId(0x80000064))
            .and_then(|(_, target)| target);
        assert_eq!(
            target.is_some(),
            values[2] != 0,
            "ACE SetMonsterState {line}"
        );
        assert!(k.world.contains_identity(EntityId(0x80000064)));
        assert!(k.inventory.container(EntityId(0x80000064)).is_some());
    }
}

#[path = "constructed_tests.rs"]
mod constructed_tests;

#[test]
fn production_birth_pvs_failure_rolls_back_then_exact_retry_retains_evidence() {
    let (mut kernel, key, shape) = setup_with_births(true);
    let roots = vec![npc(100), item(101, shape), npc(102)];
    assert_eq!(
        kernel.admit_generated_mixed_trees(key, roots.clone()),
        Err(G::Geometry)
    );
    for id in [100, 101, 102] {
        let entity = EntityId(0x8000_0000 | id);
        assert!(!kernel.world.contains_identity(entity));
        assert!(kernel.inventory.item(entity).is_none());
        assert!(kernel.population.generated_origin(entity).is_none());
    }
    assert!(kernel.generators.requests.contains_key(&key));
    assert!(kernel.take_generator_event().is_none());
    kernel
        .world
        .install_cell_visibility(vec![bace_world::PreparedCellVisibility {
            cell: bace_types::CellId(0x12340100),
            seen_outside: false,
            visible_cells: Arc::from([]),
        }])
        .unwrap();
    let receipt = kernel.admit_generated_mixed_trees(key, roots).unwrap();
    let mut births = Vec::new();
    while let Some(event) = kernel.take_generator_event() {
        if let crate::GeneratorWorldEvent::Spawned { entity, birth, .. } = event {
            let birth = birth.expect("production birth evidence");
            assert_eq!(birth.view.entity, entity);
            assert_eq!(birth.tick, kernel.tick);
            assert_eq!(birth.view.cell, 0x12340100);
            assert!(birth.observers.is_empty());
            births.push(entity);
        }
    }
    assert_eq!(births, receipt.roots);
}

#[test]
fn motion_capacity_and_retirement_are_isolated_even_at_the_last_actor_key() {
    use bace_gameplay_api::CombatRejection;
    let (mut kernel, _, _) = setup();
    let combat = &mut kernel.combat;
    let last = EntityId(u32::MAX);
    let neighbor = EntityId(u32::MAX - 1);
    combat.adopt_physical_admission(vec![
        (last, profile::profile()),
        (neighbor, profile::profile()),
    ]);
    let motions = profile::motion_assets().0;
    let (motion, _, chain) = &motions[0];
    for i in 0..128 {
        let mut action = (**chain).clone();
        action.motion += i;
        combat
            .register_physical_motion(last, action.motion, 1., Arc::new(action))
            .unwrap();
    }
    assert_eq!(
        combat.validate_physical_motions(last, &motions),
        Err(CombatRejection::Capacity)
    );
    combat
        .validate_physical_motions(neighbor, &motions)
        .unwrap();
    combat
        .register_physical_motion(neighbor, *motion, 1., chain.clone())
        .unwrap();
    combat.retire_actor(last);
    combat.validate_physical_motions(last, &motions).unwrap();
    assert_eq!(
        combat.validate_physical_motions(neighbor, &motions),
        Err(CombatRejection::InvalidRequest)
    );
}

fn generation_source(template: u32, kind: u32, message: &str) -> crate::PreparedNpcScriptSource {
    crate::PreparedNpcScriptSource {
        identity: crate::NpcScriptIdentity {
            template,
            program_hash: [1; 32],
            content_generation: [2; 32],
        },
        activation_target: None,
        properties: bace_entity::EntityProperties::new(16).unwrap(),
        use_radius: 3.,
        program: Arc::new(
            bace_emotes::NativeProgram::prepare(
                vec![bace_content::Emote {
                    category: 9,
                    probability: 1.,
                    actions: vec![bace_content::EmoteAction {
                        r#type: kind,
                        message: Some(message.into()),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                Default::default(),
            )
            .unwrap(),
        ),
    }
}

#[test]
fn external_generation_waits_for_recovery_and_skips_rejections_and_restores() {
    // ACE 47edade3 EmoteManager.OnGeneration:1933–1935 is category 9 with
    // no target for both the monster and its sibling ground item.
    let creature = EntityId(0x8000_0064);
    let item_id = EntityId(0x8000_0065);
    let script = generation_source(200, 8, "born");
    let mut object = script.clone();
    object.identity.template = 300;
    let sources = vec![(creature, script), (item_id, object)];
    let mut checkpoints = Vec::new();
    for restored in [false, true] {
        let (mut k, key, shape) = setup();
        k.seed_npc_ticket_epoch(2).unwrap();
        k.configure_npc_services_without_catalogs(
            Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1000,
        )
        .unwrap();
        let command = |roots| crate::GeneratorCommand {
            correlation: 1,
            action: crate::GeneratorAction::AdmitWithScripts {
                sources: sources.clone(),
                action: Box::new(crate::GeneratorAction::AdmitMixedTrees { key, roots }),
            },
        };
        let rejected =
            k.handle_generator_command(command(vec![npc(100), item(101, shape.clone())]));
        assert!(rejected.result.is_err());
        assert!(!k.npcs.has_source(creature));
        assert!(!k.npcs.has_source(item_id));
        let accepted =
            k.handle_generator_command(command(vec![npc(100), item(101, shape), npc(102)]));
        assert_eq!(accepted.result, Ok(()));
        for (actor, source) in &sources {
            assert!(k.npc_admission_pending(*actor));
            k.npcs.bind_admitted(*actor, source.identity).unwrap();
        }
        assert!(k.step_native_npcs().is_empty());
        assert!(k.take_npc_notification().is_none());
        if restored {
            for checkpoint in checkpoints.drain(..) {
                k.restore_npc_source(checkpoint).unwrap();
            }
        }
        k.acknowledge_npc_recovery_ready(creature).unwrap();
        k.acknowledge_npc_recovery_ready(item_id).unwrap();
        assert!(k.step_native_npcs().is_empty());
        if !restored {
            for actor in [creature, item_id] {
                let notification = k.take_npc_notification().unwrap();
                assert_eq!(notification.context.source, actor);
                assert_eq!(notification.context.target, None);
                assert!(
                    matches!(notification.operation,bace_gameplay_api::NpcOperation::Text {text,..} if text == "born")
                );
                checkpoints.push(k.checkpoint_npc_source(actor).unwrap());
            }
        }
        assert!(k.take_npc_notification().is_none());
        k.tick += 300;
        assert!(k.step_native_npcs().is_empty());
        assert!(k.take_npc_notification().is_none());
    }
}

#[test]
fn generation_broadcast_requires_matching_world_item_and_successful_placement() {
    use crate::GeneratorAction;
    use bace_gameplay_api::{NpcOperation, NpcTextKind};

    // ACE-World v0.9.295 portal 34517, set 86999, action 192741.
    // ACE GeneratorProfile.Spawn_Default -> EnterWorld -> OnGeneration.
    const MESSAGE: &str = "A Door appears on the North wall.";
    for trees in [false, true] {
        let (mut k, key, shape) = setup_destination(false, 65);
        k.seed_npc_ticket_epoch(2).unwrap();
        k.configure_npc_services_without_catalogs(
            Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1000,
        )
        .unwrap();
        let source = generation_source(34517, 17, MESSAGE);
        let mut items = Vec::new();
        for id in 100..=102 {
            let Root::Item {
                items: mut rows, ..
            } = item(id, shape.clone())
            else {
                unreachable!()
            };
            rows[0].template = 34517;
            items.extend(rows);
        }
        let first = items[0].id;
        let last = items[2].id;
        let mut shapes = vec![shape; 3];
        if trees {
            // A failed placement is omitted from a successful tree receipt.
            shapes[2] = Arc::new(
                bace_physics::CollisionShape::prepare(
                    vec![bace_physics::CollisionSphere {
                        center: bace_geometry::Vec3::new(0., 0., 100.),
                        radius: 100.,
                    }],
                    0.1,
                    0.1,
                )
                .unwrap(),
            );
        }
        let action = if trees {
            GeneratorAction::AdmitItemTrees {
                key,
                roots: items.iter().map(|i| i.id).collect(),
                items,
                containers: vec![],
                shapes: Some(shapes),
            }
        } else {
            GeneratorAction::AdmitItems {
                key,
                items,
                containers: vec![],
                shapes: Some(shapes),
            }
        };
        let mut stale = source.clone();
        stale.identity.template = 34518;
        let rejected = k.admit_generator_script_batch(1, vec![(first, stale)], action.clone());
        assert_eq!(rejected.result, Err(G::Invalid));
        assert!(!k.world.contains_identity(first));
        assert!(!k.npcs.has_source(first));
        let mut sources = vec![(first, source.clone())];
        if trees {
            sources.push((last, source.clone()));
        }
        let outcome = k.admit_generator_script_batch(2, sources, action);
        assert_eq!(outcome.result, Ok(()));
        if trees {
            assert_eq!(outcome.admission.unwrap().failed_roots, vec![last]);
        }
        assert!(!k.npcs.has_source(last));
        k.npcs.bind_admitted(first, source.identity).unwrap();
        k.acknowledge_npc_recovery_ready(first).unwrap();
        assert!(k.step_native_npcs().is_empty());
        let note = k.take_npc_notification().unwrap();
        assert_eq!(note.context.source, first);
        assert_eq!(note.context.target, None);
        assert!(matches!(note.operation,
            NpcOperation::Text { kind: NpcTextKind::Local, text, .. } if text == MESSAGE
        ));
        assert!(k.step_native_npcs().is_empty());
        assert!(k.take_npc_notification().is_none());
    }
}

#[test]
fn static_region_object_with_generation_script_has_no_generator_birth() {
    // ACE WorldObject.EnterWorld:729 checks Generator != null.
    let (_, world, _, geometry, _) = fixture::physical_fixture();
    let mut k = Kernel::new(bace_world::World::default(), 16).unwrap();
    let random = Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap());
    k.configure_generators(random.clone(), 1000, true).unwrap();
    k.seed_npc_ticket_epoch(2).unwrap();
    k.configure_npc_services_without_catalogs(random, 1000)
        .unwrap();
    let actor = EntityId(0x7123_4001);
    let source = generation_source(34517, 17, "A Door appears on the North wall.");
    k.admit_generator_region(crate::PreparedGeneratorRegion {
        landblock: 0x1234,
        epoch: 1,
        revision: 1,
        geometry: world.geometry().unwrap().clone(),
        roots: vec![crate::PreparedGeneratorRoot {
            chest: None,
            script: Some(source.clone()),
            entity: actor,
            location: bace_gameplay_api::GeneratorLocation {
                cell: 0x12340100,
                origin: [10., 10., 0.],
                rotation: [0., 0., 0., 1.],
            },
            shape: geometry.shape,
            authored_static: true,
            authored_ethereal: false,
            portal: None,
            creature: None,
            loadout: None,
        }],
        containers: vec![],
        definitions: vec![],
        templates: vec![],
        creatures: vec![],
    })
    .unwrap();
    k.npcs.bind_admitted(actor, source.identity).unwrap();
    k.acknowledge_npc_recovery_ready(actor).unwrap();
    assert!(k.step_native_npcs().is_empty());
    k.tick += 300;
    assert!(k.step_native_npcs().is_empty());
    assert!(k.take_npc_notification().is_none());
}

#[test]
fn generated_script_lives_until_death_work_and_exact_corpse_receipt_finish() {
    use crate::{CombatEvent, PveServiceAction as A, PveServiceCommand};
    let (mut k, key, shape) = setup();
    let actor = EntityId(0x8000_0064);
    k.seed_npc_ticket_epoch(2).unwrap();
    k.configure_npc_services_without_catalogs(
        Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
        1000,
    )
    .unwrap();
    let identity = crate::NpcScriptIdentity {
        template: 200,
        program_hash: [1; 32],
        content_generation: [2; 32],
    };
    let mut properties = bace_entity::EntityProperties::new(16).unwrap();
    properties
        .adopt(
            properties
                .propose(
                    bace_entity::PropertyFamily::Bool,
                    29,
                    Some(bace_entity::PropertyValue::Bool(true)),
                )
                .unwrap(),
        )
        .unwrap();
    let script = crate::PreparedNpcScriptSource {
        identity,
        activation_target: None,
        properties,
        use_radius: 3.,
        program: Arc::new(
            bace_emotes::NativeProgram::prepare(
                vec![bace_content::Emote {
                    category: 3,
                    probability: 1.,
                    actions: vec![bace_content::EmoteAction {
                        r#type: 8,
                        message: Some("last words".into()),
                        delay: 1.,
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                Default::default(),
            )
            .unwrap(),
        ),
    };
    let command = crate::GeneratorCommand {
        correlation: 1,
        action: crate::GeneratorAction::AdmitWithScripts {
            sources: vec![(actor, script)],
            action: Box::new(crate::GeneratorAction::AdmitMixedTrees {
                key,
                roots: vec![npc(100), item(101, shape), npc(102)],
            }),
        },
    };
    assert_eq!(k.handle_generator_command(command).result, Ok(()));
    k.npcs.bind_admitted(actor, identity).unwrap();
    k.acknowledge_npc_recovery_ready(actor).unwrap();
    let body = k.world.combatant_mut(actor).unwrap();
    let maximum = body.profile().maximum_health;
    body.damage(maximum).unwrap();
    let epoch = body.incarnation();
    let event = CombatEvent::Damage {
        target: actor,
        target_incarnation: epoch,
        attacker: None,
        death_blow: None,
        amount: maximum,
        current: 0,
        maximum,
        killed: true,
        revision: body.revision(),
    };
    assert!(k.population.ingest(
        event,
        &k.world,
        &mut k.characters,
        k.tick,
        (true, false),
        |_| false
    ));
    k.population
        .record_monster_death(&k.world, actor, epoch, None);
    let mut rejected = vec![];
    k.deliver_monster_emotes(&mut rejected);
    assert!(rejected.is_empty());
    k.tick += 300;
    k.population
        .maintain_with_scripts(&mut k.world, k.tick, |id| k.npcs.can_retire_idle_source(id));
    assert!(k.population.take_proposal().is_none());
    assert!(k.world.body(actor).is_ok());
    assert!(k.step_native_npcs().is_empty());
    assert_eq!(k.take_npc_notification().unwrap().context.source, actor);
    k.population
        .maintain_with_scripts(&mut k.world, k.tick, |id| k.npcs.can_retire_idle_source(id));
    let proposal = k.population.take_proposal().unwrap();
    assert!(proposal.no_corpse && proposal.awaiting_loot_stage && proposal.drops.is_empty());
    let operation = proposal.operation;
    let submit = |k: &mut Kernel, action| {
        k.handle_pve_service(PveServiceCommand {
            correlation: 2,
            action,
        });
        k.take_pve_service_outcome().unwrap()
    };
    let staged = submit(
        &mut k,
        A::Stage {
            operation,
            forest: Box::default(),
        },
    );
    assert_eq!(staged.result, Ok(()));
    assert!(staged.retired_script.is_none());
    k.population.clear_empty_shared_reward(operation).unwrap();
    k.population.maintain(&mut k.world, k.tick);
    let proposal = k.population.take_proposal().unwrap();
    let receipt = |corpse| A::Committed {
        operation,
        corpse,
        items: vec![],
        credits: proposal.experience_state.clone(),
        social: None,
    };
    let rejected = submit(&mut k, receipt(Some(EntityId(5))));
    assert!(rejected.result.is_err() && rejected.retired_script.is_none());
    assert!(k.npcs.has_source(actor));
    let accepted = submit(&mut k, receipt(None));
    assert_eq!(accepted.result, Ok(()));
    assert_eq!(accepted.tick, k.tick);
    assert_eq!(accepted.retired_script, Some(identity));
    assert!(!k.npcs.has_source(actor));
    assert!(k.world.body(actor).is_err());
    let duplicate = submit(&mut k, receipt(None));
    assert!(duplicate.result.is_err() && duplicate.retired_script.is_none());
}

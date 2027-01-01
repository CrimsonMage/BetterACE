mod compound;
use super::*;
use bace_entity::{Actor, Combatant, CombatantProfile, EntityProperties};
use bace_geometry::{Aabb, Vec3};
use bace_motion::Capabilities;
use bace_physics::{Body, SyntheticScene};
use bace_types::CellId;
use std::sync::Arc;
fn fixture() -> (Kernel, crate::npc::PreparedNpcScriptSource) {
    let mut world = bace_world::World::default();
    let cell = CellId(1);
    world
        .register_scene(
            cell,
            SyntheticScene::new(
                0.,
                Aabb::new(Vec3::new(-10., -10., -1.), Vec3::new(10., 10., 10.)).unwrap(),
                vec![],
            )
            .unwrap(),
        )
        .unwrap();
    for id in 1..=2 {
        let body = Body::spawn_oriented(
            world.scene(cell).unwrap(),
            Vec3::new(id as f32, 0., 0.5),
            0.5,
            Capabilities {
                speed: 1.,
                jump_impulse: 1.,
            },
            0.,
            1.,
        )
        .unwrap();
        world
            .insert(Actor {
                id: EntityId(id),
                cell,
                body,
            })
            .unwrap();
        world
            .register_combatant(
                EntityId(id),
                Combatant::new(CombatantProfile {
                    maximum_health: 10,
                    melee_damage: 1,
                    melee_range: 2.,
                    attack_duration: 1.,
                    strike_offsets: vec![0.5],
                    player: id == 1,
                })
                .unwrap(),
            )
            .unwrap();
    }
    let kernel = Kernel::new(world, 8).unwrap();
    let script = crate::npc::PreparedNpcScriptSource {
        activation_target: None,
        identity: crate::npc::NpcScriptIdentity {
            template: 100,
            program_hash: [1; 32],
            content_generation: [2; 32],
        },
        program: Arc::new(bace_emotes::NativeProgram::prepare(vec![], Default::default()).unwrap()),
        properties: EntityProperties::new(16).unwrap(),
        use_radius: 3.,
    };
    (kernel, script)
}
#[test]
fn admitted_source_is_not_targetable_until_exact_definition_bind_and_ready() {
    let (mut kernel, script) = fixture();
    let identity = script.identity;
    kernel
        .preflight_npc_scripts(std::iter::once((EntityId(2), &script)))
        .unwrap();
    kernel.admit_npc_script(EntityId(2), script).unwrap();
    assert_eq!(
        kernel
            .world
            .attack_geometry(EntityId(1), EntityId(2), 3.0)
            .unwrap(),
        (false, false)
    );
    assert!(kernel.acknowledge_npc_recovery_ready(EntityId(2)).is_err());
    let mut wrong = identity;
    wrong.program_hash = [3; 32];
    assert!(kernel.npcs.bind_admitted(EntityId(2), wrong).is_err());
    assert!(kernel.world.npc_admission_hold(EntityId(2)).is_some());
    kernel.npcs.bind_admitted(EntityId(2), identity).unwrap();
    kernel.acknowledge_npc_recovery_ready(EntityId(2)).unwrap();
    assert!(kernel.world.npc_admission_hold(EntityId(2)).is_none());
    assert_eq!(
        kernel
            .world
            .attack_geometry(EntityId(1), EntityId(2), 3.0)
            .unwrap(),
        (true, true)
    );
    assert!(kernel.rollback_npc_script_admission(EntityId(2)).is_err());
}
#[test]
fn rejected_batch_can_remove_only_fresh_dormant_script_and_its_own_hold() {
    let (mut kernel, script) = fixture();
    kernel.admit_npc_script(EntityId(2), script).unwrap();
    kernel.rollback_npc_script_admission(EntityId(2)).unwrap();
    assert!(kernel.world.npc_admission_hold(EntityId(2)).is_none());
    assert!(!kernel.npc_admission_pending(EntityId(2)));
    kernel.rollback_npc_script_admission(EntityId(2)).unwrap();
}
#[test]
fn activation_link_is_bound_per_instance_and_cannot_change_on_duplicate_admission() {
    let (mut kernel, mut script) = fixture();
    script.activation_target = Some(EntityId(7));
    kernel
        .admit_npc_script(EntityId(2), script.clone())
        .unwrap();
    assert_eq!(
        kernel.npcs.activation_target(EntityId(2)),
        Ok(Some(EntityId(7)))
    );
    script.activation_target = Some(EntityId(8));
    assert_eq!(
        kernel.admit_npc_script(EntityId(2), script.clone()),
        Err(bace_gameplay_api::NpcFailure::Conflict)
    );
    kernel.rollback_npc_script_admission(EntityId(2)).unwrap();
    kernel.admit_npc_script(EntityId(2), script).unwrap();
    assert_eq!(
        kernel.npcs.activation_target(EntityId(2)),
        Ok(Some(EntityId(8)))
    );
}

fn start_activation(
    kernel: &mut Kernel,
    mut script: crate::npc::PreparedNpcScriptSource,
    target: Option<EntityId>,
) -> crate::NpcProposal {
    use bace_content::{Emote, EmoteAction};
    kernel.seed_npc_ticket_epoch(1).unwrap();
    kernel
        .configure_npc_services_without_catalogs(
            Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1,
        )
        .unwrap();
    script.activation_target = target;
    script.program = Arc::new(
        bace_emotes::NativeProgram::prepare(
            vec![Emote {
                category: 7,
                probability: 1.,
                actions: vec![EmoteAction {
                    r#type: 15,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            Default::default(),
        )
        .unwrap(),
    );
    let identity = script.identity;
    let source = EntityId(2);
    kernel.admit_npc_script(source, script).unwrap();
    kernel.npcs.bind_admitted(source, identity).unwrap();
    kernel.acknowledge_npc_recovery_ready(source).unwrap();
    assert!(
        kernel
            .start_npc_emote(
                source,
                Some(EntityId(1)),
                bace_emotes::NativeTrigger {
                    category: 7,
                    ..Default::default()
                },
                [9; 16],
                33,
                true
            )
            .unwrap()
    );
    for _ in 0..4 {
        kernel.step().unwrap();
        if let Some(proposal) = kernel.take_npc_proposal() {
            assert_eq!(
                proposal.effect,
                crate::NpcEffect::Service(bace_gameplay_api::NpcOperation::Activate)
            );
            return proposal;
        }
    }
    panic!("missing Activate proposal");
}

#[test]
fn activation_vm_resolves_explicit_remote_door_once_for_the_exact_proposal() {
    use crate::{PreparedDoor, PreparedDoorAnimation, PreparedDoorHook};
    let (mut kernel, script) = fixture();
    let door = EntityId(17);
    let animation = |ethereal| PreparedDoorAnimation {
        duration_ticks: 2,
        hooks: vec![PreparedDoorHook {
            offset_ticks: 1,
            ethereal,
        }],
    };
    kernel
        .register_door(
            door,
            PreparedDoor {
                style: 0x3d,
                collider: bace_world::DoorCollider {
                    cell: CellId(1),
                    position: Vec3::new(8., 0., 0.5),
                    bounds: Aabb::new(Vec3::new(7.9, -1., 0.), Vec3::new(8.1, 1., 2.)).unwrap(),
                    solid: true,
                },
                initially_open: false,
                initially_locked: false,
                lock_code: None,
                reset_interval_ticks: None,
                use_radius: 1.,
                open: animation(true),
                close: animation(false),
            },
        )
        .unwrap();
    let proposal = start_activation(&mut kernel, script, Some(door));
    let mut wrong = proposal.clone();
    wrong.context.source = EntityId(1);
    assert_eq!(
        kernel.apply_npc_generate(&wrong),
        Err(bace_gameplay_api::NpcFailure::Conflict)
    );
    assert!(kernel.take_door_event().is_none());
    kernel.apply_npc_generate(&proposal).unwrap();
    let event = kernel.take_door_event().unwrap();
    assert_eq!(event.door, door);
    assert!(event.activated && event.motion.unwrap().open);
    assert!(kernel.apply_npc_generate(&proposal).is_err());
    assert!(kernel.take_door_event().is_none());
    assert!(kernel.world.door(door).unwrap().solid);
    kernel.step().unwrap();
    // The first poll observes the motion start tick. The hook is at offset one.
    assert!(kernel.world.door(door).unwrap().solid);
    kernel.step().unwrap();
    assert!(!kernel.world.door(door).unwrap().solid);
}

#[test]
fn activation_without_a_link_or_an_owning_generator_is_not_a_success() {
    let (mut kernel, script) = fixture();
    let proposal = start_activation(&mut kernel, script, None);
    assert_eq!(
        kernel.apply_npc_generate(&proposal),
        Err(bace_gameplay_api::NpcFailure::MissingContent)
    );
}

use crate::kernel::generator_mixed::tests::definition as generator_fixture;

#[test]
fn activation_targets_only_active_generate_responses_and_preserves_explicit_precedence() {
    let generator = EntityId(27);
    for (target, response, member, succeeds) in [
        (Some(generator), 0x10000, false, true),
        (Some(generator), 0, false, false),
        (Some(generator), 0x800, false, false),
        (None, 0x10000, true, true),
        (Some(EntityId(31)), 0x10000, true, false),
    ] {
        let (mut kernel, script) = fixture();
        let proposal = start_activation(&mut kernel, script, target);
        let mut definition = generator_fixture::definition();
        definition.identity.entity = generator;
        definition.location.cell = 1;
        definition.activation_response = response;
        definition.maximum_count = 2;
        definition.profiles[0].max_create = 2;
        definition.profiles[0].where_create = 8;
        kernel
            .configure_generators(
                Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
                0,
                true,
            )
            .unwrap();
        kernel.register_generator(Arc::new(definition)).unwrap();
        if member {
            kernel
                .generators
                .machines
                .get_mut(&generator)
                .unwrap()
                .adopt_restored_contained_member(0, EntityId(2), 10)
                .unwrap();
        }
        assert_eq!(
            kernel.apply_npc_generate(&proposal).is_ok(),
            succeeds,
            "target {target:?}, response {response}, member {member}"
        );
        assert_eq!(
            kernel.generators.machines[&generator].pending() > 0,
            succeeds
        );
    }
}

#[test]
fn activation_uses_current_target_response_and_runs_only_its_script() {
    use bace_content::{Emote, EmoteAction};
    use bace_entity::{PropertyFamily as F, PropertyValue as V};
    let set = |category, sound| Emote {
        category,
        probability: 1.,
        actions: vec![EmoteAction {
            r#type: 9,
            sound: Some(sound),
            ..Default::default()
        }],
        ..Default::default()
    };
    for (response, active, expected) in [
        (2, 1, Some(7)),
        (0x800, 1, Some(8)),
        (0x800, 0, None),
        (0x1000, 1, None),
    ] {
        let (mut kernel, script) = fixture();
        let target = EntityId(1);
        let proposal = start_activation(&mut kernel, script, Some(target));
        let properties = EntityProperties::restore_snapshot(
            1,
            vec![
                (F::Int, 83, V::Int(response)),
                (F::Int, 119, V::Int(active)),
            ],
        )
        .unwrap();
        kernel
            .register_native_npc_with_properties(
                target,
                Arc::new(
                    bace_emotes::NativeProgram::prepare(
                        vec![set(7, 7), set(8, 8)],
                        Default::default(),
                    )
                    .unwrap(),
                ),
                0.,
                properties,
            )
            .unwrap();
        assert_eq!(
            kernel.apply_npc_generate(&proposal).is_ok(),
            expected.is_some()
        );
        kernel.step().unwrap();
        assert_eq!(
            kernel
                .take_npc_notification()
                .map(|n| (n.context.source, n.operation)),
            expected.map(|v| (target, bace_gameplay_api::NpcOperation::Sound(v)))
        );
        assert!(kernel.take_npc_notification().is_none());
    }
}

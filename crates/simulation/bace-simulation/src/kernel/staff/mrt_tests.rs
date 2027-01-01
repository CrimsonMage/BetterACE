//! ACE 47edade3 AdminCommands.HandleMRT requires a world Sentinel and
//! Player.HandleMRT toggles a boolean on the issuing player.
use super::*;
use bace_character::{CharacterProgression, ProgressionTables, RankTable};
use bace_gameplay_api::{
    SessionId,
    staff::{StaffAction, StaffCommand, StaffPrivileges},
};
use bace_types::AccountId;
use std::sync::Arc;

fn fixture() -> (Kernel, StaffRegistration) {
    registered(crate::synthetic_scenario(1, 1).unwrap())
}

fn registered(mut kernel: Kernel) -> (Kernel, StaffRegistration) {
    let rank = RankTable::new(&[0, 10]).unwrap();
    let binding = CharacterBinding {
        actor: EntityId(1),
        account: AccountId(7),
        session: SessionId(9),
    };
    kernel
        .register_character(
            binding,
            CharacterProgression::new(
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
            .unwrap(),
        )
        .unwrap();
    let registration = StaffRegistration {
        binding,
        privileges: StaffPrivileges {
            account_access: 2,
            sentinel: true,
            ..Default::default()
        },
    };
    kernel.register_staff(registration).unwrap();
    (kernel, registration)
}

fn command(binding: CharacterBinding, sequence: u32, sudo: bool) -> StaffCommand {
    StaffCommand {
        token: u64::from(sequence),
        action: StaffAction::ToggleHouseBarriers {
            context: ActionContext {
                actor: binding.actor,
                session: binding.session,
                account: binding.account,
                sequence,
            },
            sudo,
        },
    }
}

fn apply(
    k: &mut Kernel,
    binding: CharacterBinding,
    sequence: u32,
    sudo: bool,
    expected: Result<bool, StaffError>,
) {
    k.apply_staff_command(command(binding, sequence, sudo))
        .unwrap();
    if let Ok(enabled) = expected {
        assert_eq!(
            k.take_staff_event(),
            Some(StaffEvent::HouseBarriers { binding, enabled })
        );
    }
    assert_eq!(
        k.take_staff_event(),
        Some(StaffEvent::Outcome {
            token: u64::from(sequence),
            actor: Some(binding.actor),
            result: expected.map(|_| ())
        })
    );
    assert!(k.take_staff_event().is_none());
}

#[test]
fn mrt_toggles_once_per_request_and_ends_on_detach() {
    let (mut k, reg) = fixture();
    let b = reg.binding;
    assert!(!k.staff.ignores_house_barriers(b));
    apply(&mut k, b, 1, false, Ok(true));
    apply(&mut k, b, 1, false, Err(StaffError::Stale));
    let replacement = CharacterBinding {
        session: SessionId(10),
        ..b
    };
    apply(&mut k, replacement, 2, false, Err(StaffError::NotBound));
    assert_eq!(
        k.refresh_staff(StaffRegistration {
            binding: replacement,
            privileges: Default::default()
        }),
        Err(StaffError::NotBound)
    );
    assert!(k.take_staff_event().is_none());
    assert!(!k.staff.ignores_house_barriers(replacement));
    assert!(k.staff.ignores_house_barriers(b));
    apply(&mut k, b, 2, false, Ok(false));
    assert!(!k.staff.ignores_house_barriers(b));
    apply(&mut k, b, 3, false, Ok(true));
    k.remove_staff(b).unwrap();
    k.register_staff(reg).unwrap();
    assert!(!k.staff.ignores_house_barriers(b));
}

#[test]
fn mrt_requires_current_account_and_authorized_role_or_sudo() {
    let (mut k, mut reg) = fixture();
    let b = reg.binding;
    reg.privileges.sentinel = false;
    k.refresh_staff(reg).unwrap();
    apply(&mut k, b, 1, false, Err(StaffError::NotAuthorized));
    apply(&mut k, b, 2, true, Ok(true));
    reg.privileges.sentinel = true;
    reg.privileges.account_access = 1;
    k.refresh_staff(reg).unwrap();
    assert_eq!(
        k.take_staff_event(),
        Some(StaffEvent::HouseBarriers {
            binding: b,
            enabled: false
        })
    );
    assert!(!k.staff.ignores_house_barriers(b));
    apply(&mut k, b, 3, false, Err(StaffError::NotAuthorized));
    apply(&mut k, b, 4, true, Err(StaffError::NotAuthorized));
    reg.privileges.account_access = 2;
    k.refresh_staff(reg).unwrap();
    assert!(!k.staff.ignores_house_barriers(b));
    apply(&mut k, b, 5, false, Ok(true));
    reg.privileges.sentinel = false;
    k.refresh_staff(reg).unwrap();
    assert_eq!(
        k.take_staff_event(),
        Some(StaffEvent::HouseBarriers {
            binding: b,
            enabled: false
        })
    );
    assert!(!k.staff.ignores_house_barriers(b));
}

// Same two-cell sweep as bace-world/tests/projectile_geometry.rs. Here
// the permission callback comes from the actual simulation and staff gate.
mod threshold {
    use super::{Kernel, apply, registered};
    use bace_entity::Actor;
    use bace_geometry::Vec3;
    use bace_motion::Capabilities;
    use bace_physics::{
        CellPortalGeometry, CollisionPlane, CollisionShape, CollisionSphere, GdlePolygon,
        GeometryCell, GeometryRegion, GeometrySpawn,
    };
    use bace_types::{CellId, EntityId};
    use bace_world::World;
    use std::sync::Arc;
    fn cell(id: u32, left: f32, right: f32) -> GeometryCell {
        GeometryCell {
            id,
            terrain: false,
            restriction: None,
            solids: vec![],
            static_primitives: vec![],
            faces: vec![],
            portals: vec![],
            boundary: vec![
                CollisionPlane {
                    normal: Vec3::new(1.0, 0.0, 0.0),
                    distance: -left,
                },
                CollisionPlane {
                    normal: Vec3::new(-1.0, 0.0, 0.0),
                    distance: right,
                },
            ],
        }
    }
    fn portal(x: f32, destination: u32, translation: Vec3) -> CellPortalGeometry {
        CellPortalGeometry {
            destination,
            translation,
            polygon: GdlePolygon::prepare(vec![
                Vec3::new(x, -5.0, 0.0),
                Vec3::new(x, 5.0, 0.0),
                Vec3::new(x, 5.0, 8.0),
                Vec3::new(x, -5.0, 8.0),
            ])
            .unwrap(),
        }
    }
    fn actor(world: &mut World, id: u32, cell: u32, position: Vec3) {
        let shape = Arc::new(
            CollisionShape::prepare(
                vec![CollisionSphere {
                    center: Vec3::ZERO,
                    radius: 0.3,
                }],
                0.0,
                0.0,
            )
            .unwrap(),
        );
        let body = world
            .prepare_geometry_body(GeometrySpawn {
                cell,
                position,
                shape,
                capabilities: Capabilities {
                    speed: 3.0,
                    jump_impulse: 1.0,
                },
                heading: 0.0,
                maximum_turn_rate: 1.0,
            })
            .unwrap();
        world
            .insert(Actor {
                id: EntityId(id),
                cell: CellId(cell),
                body,
            })
            .unwrap();
    }

    #[test]
    fn mrt_only_permits_a_restricted_cell_sweep_while_enabled_and_entered() {
        use bace_entity::{Combatant, CombatantProfile};
        use bace_motion::MotionIntent;
        for (entered, toggles, granted) in [
            (true, 0, false),
            (true, 1, true),
            (true, 2, false),
            (false, 1, false),
        ] {
            let mut near = cell(0x860201b3, 0.0, 5.0);
            let mut far = cell(0x860201b4, 5.0, 10.0);
            near.portals.push(portal(5.0, far.id, Vec3::ZERO));
            far.portals.push(portal(5.0, near.id, Vec3::ZERO));
            far.restriction = Some(0x7860_2001);
            let (source, destination) = (near.id, far.id);
            let mut world = World::default();
            world
                .install_geometry(Arc::new(GeometryRegion::prepare(vec![near, far]).unwrap()))
                .unwrap();
            actor(&mut world, 1, source, Vec3::new(4.95, 0., 2.));
            let id = EntityId(1);
            world
                .register_combatant(
                    id,
                    Combatant::new(CombatantProfile {
                        maximum_health: 100,
                        melee_damage: 1,
                        melee_range: 3.,
                        attack_duration: 1.,
                        strike_offsets: vec![0.5],
                        player: true,
                    })
                    .unwrap(),
                )
                .unwrap();

            let (mut kernel, reg) = registered(Kernel::new(world, 64).unwrap());
            kernel
                .register_character_ui(
                    reg.binding,
                    crate::OwnedUiState {
                        state: Default::default(),
                        known_spells: vec![],
                        component_templates: vec![],
                        entered: false,
                    },
                )
                .unwrap();
            if entered {
                kernel.character_entered(reg.binding).unwrap();
            }
            for sequence in 1..=toggles {
                apply(&mut kernel, reg.binding, sequence, false, Ok(sequence == 1));
            }
            kernel
                .world
                .body_mut(id)
                .unwrap()
                .submit_intent(
                    0,
                    1,
                    MotionIntent::new(Vec3::new(1., 0., 0.), false).unwrap(),
                )
                .unwrap();
            kernel.step_physics_with_fall_damage().unwrap();
            assert_eq!(
                kernel.world.actor_state(id).unwrap().0,
                CellId(if granted { destination } else { source }),
                "entered={entered}, toggles={toggles}"
            );
            assert_eq!(
                kernel.world.take_geometry_blocked(),
                (!granted).then_some((id, bace_physics::GeometryError::Restricted(0x7860_2001)))
            );
        }
    }
}

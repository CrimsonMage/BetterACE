use super::*;

#[test]
fn scaled_combat_cohorts_preserve_the_standalone_role_mix() {
    assert_eq!(combat_roles(4, false), 1);
    assert_eq!(combat_roles(100, false), 12);
    assert_eq!(combat_roles(250, false), 30);
    assert_eq!(combat_roles(255, false), 31);
    assert_eq!(combat_roles(255, true), 32);
    assert_eq!(combat_roles(500, false), 60);
    assert_eq!(combat_roles(1_000, false), 120);
}

#[test]
fn scaled_plan_requires_one_distinct_approved_seat_per_combat_role() {
    let count = 250;
    let mut plan = EncounterPlan {
        version: 1,
        players: count,
        seats: (0..combat_roles(count, false))
            .map(|ordinal| CombatSeat {
                index: ordinal * 4,
                position: Position {
                    obj_cell_id: 0x8602_026c + ordinal as u32,
                    position_x: 12.0,
                    rotation_w: 1.0,
                    ..Default::default()
                },
                anchor: EncounterAnchor {
                    authored: 0x7860_206b + ordinal as u32,
                    cell: 0x8602_026c + ordinal as u32,
                    origin: [11.0, 0.0, 0.0],
                },
            })
            .collect(),
    };
    assert!(plan.validate(count).is_ok());
    assert_eq!(plan.seat(116).unwrap().index, 116);
    assert!(plan.seat(117).is_none());
    assert!(plan.seat(120).is_none());
    assert!(plan.validate(500).is_err());

    plan.seats[1].anchor.authored = plan.seats[0].anchor.authored;
    assert!(plan.validate(count).is_err());
}

#[test]
fn group_plan_requires_four_separate_positions_at_each_exact_anchor() {
    let players = 1_000;
    let mut plan = EncounterPlan {
        version: 2,
        players,
        seats: (0..combat_roles(players, true))
            .map(|i| {
                let cell = 0x8602_026c + (i / 4) as u32;
                let (x, y) = [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)][i % 4];
                CombatSeat {
                    index: i * 4,
                    position: Position {
                        obj_cell_id: cell,
                        position_x: x,
                        position_y: y,
                        rotation_w: 1.,
                        ..Default::default()
                    },
                    anchor: EncounterAnchor {
                        authored: 0x7860_206b + (i / 4) as u32,
                        cell,
                        origin: [0.; 3],
                    },
                }
            })
            .collect(),
    };
    assert!(plan.validate(players).is_ok());
    plan.players = 255;
    plan.seats.truncate(32);
    plan.validate(255).unwrap();
    assert_eq!(assigned_roles(255, Some(&plan)), 32);
    assert!(plan.seat(124).is_some());
    let players = 255;
    plan.seats[1].position = plan.seats[0].position.clone();
    assert!(plan.validate(players).is_err());
    plan.seats[1].position.position_x = -1.5;
    assert!(plan.validate(players).is_ok());
    plan.seats[1].anchor.origin[1] = 0.1;
    assert!(plan.validate(players).is_err());
}

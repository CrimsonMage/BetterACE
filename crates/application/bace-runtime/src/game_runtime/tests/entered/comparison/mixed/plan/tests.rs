use super::*;

#[test]
fn scaled_combat_cohorts_preserve_the_standalone_role_mix() {
    assert_eq!(combat_roles(4), 1);
    assert_eq!(combat_roles(100), 12);
    assert_eq!(combat_roles(250), 30);
    assert_eq!(combat_roles(500), 60);
    assert_eq!(combat_roles(1_000), 120);
}

#[test]
fn scaled_plan_requires_one_distinct_approved_seat_per_combat_role() {
    let count = 250;
    let mut plan = EncounterPlan {
        version: 1,
        players: count,
        seats: (0..combat_roles(count))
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

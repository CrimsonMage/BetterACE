use bace_character::*;
#[test]
fn carrying_capacity_and_refused_jump_boundaries() {
    let load = encumbrance(100, 1, 18000).unwrap();
    assert_eq!(load.capacity, 18000);
    assert_eq!(load.maximum_inventory_burden, 54000);
    assert_eq!(load.modifier, 1.0);
    assert_eq!(encumbrance(100, 1, 36000).unwrap().modifier, 0.0);
    assert!(encumbrance(100, 1, 35999).unwrap().permits_jump());
    assert!(!encumbrance(100, 1, 36000).unwrap().permits_jump());
    assert!(!encumbrance(100, 1, 36001).unwrap().permits_jump());
    let jump = JumpInput {
        skill: 100,
        burden: 1.0,
        scale: 1.0,
        extent: 1.0,
        stamina: 13,
        pk_timer_active: false,
    };
    assert_eq!(jump_proposal(jump), Err(LocomotionError::TooTired));
    assert_eq!(
        jump_proposal(JumpInput {
            stamina: 14,
            ..jump
        })
        .unwrap()
        .remaining_stamina,
        0
    );
    assert_eq!(
        jump_proposal(JumpInput {
            extent: f32::NAN,
            ..jump
        }),
        Err(LocomotionError::InvalidInput)
    );
    assert!(encumbrance(u32::MAX, 5, 0).is_err());
}

#[test]
fn jump_stamina_matches_gdle_and_indexed_retail_at_rounding_boundaries() {
    // GDLE 353cbab5 MovementSystem::JumpStaminaCost, with the same binary32
    // arguments as Vitaeum a8b6e6cf movement.rs. ACE 47edade3 uses f32
    // intermediates and produces 3 and 129 for the first two vectors.
    for (extent, burden, pk_timer_active, cost) in [
        (0.2, 0.125, false, 4),
        (0.29, 0., true, 128),
        (1., 0., false, 6),
        (0., 0., false, 2),
        (1., 1., true, 200),
    ] {
        let input = JumpInput {
            skill: 200,
            scale: 1.,
            stamina: cost,
            extent,
            burden,
            pk_timer_active,
        };
        let jump = jump_proposal(input).unwrap();
        assert_eq!((jump.stamina_cost, jump.remaining_stamina), (cost, 0));
        assert_eq!(
            jump_proposal(JumpInput {
                stamina: cost - 1,
                ..input
            }),
            Err(LocomotionError::TooTired)
        );
    }
}

use super::*;

#[test]
fn stamina_recovery_uses_authored_rate_stance_and_private_revision() {
    for (mode, expected) in [(1, [53, 56]), (2, [51, 53])] {
        let (mut kernel, mut input) = fixture();
        let mut source = (*input.physical_source).clone();
        let mut weenie = (*source.weenie).clone();
        weenie.properties.floats.extend([
            bace_content::Property { id: 1, value: 5.0 },
            bace_content::Property { id: 4, value: 3.0 },
        ]);
        source.weenie = Arc::new(weenie);
        input.physical_source = Arc::new(source);
        input.combatant.set_mode(mode);
        let binding = input.binding;
        assert!(kernel.admit_player(input).is_ok());
        kernel.character_entered(binding).unwrap();
        for current in expected {
            for _ in 0..149 {
                kernel.step().unwrap();
            }
            assert!(kernel.take_magic_event().is_none());
            kernel.step().unwrap();
            let combatant = kernel.world().combatant(binding.actor).unwrap();
            assert_eq!(
                combatant.vital(EntityVital::Stamina).unwrap().current,
                current
            );
            let revision = combatant.revision();
            let event = kernel.take_magic_event().unwrap();
            assert!(matches!(event, MagicEvent::Vital {
                actor,
                incarnation,
                vital: EntityVital::Stamina,
                after,
                revision: observed,
                ..
            } if actor == binding.actor && incarnation == binding.session.0
                && after == current && observed == revision));
        }
    }
}

fn heartbeat_input(rank: i32, rates: [f64; 3]) -> (Kernel, PreparedPlayerAdmission) {
    let (kernel, mut input) = fixture();
    let source = Arc::make_mut(&mut input.physical_source);
    Arc::make_mut(&mut source.weenie).properties.floats.extend([
        bace_content::Property { id: 1, value: 1.0 },
        bace_content::Property {
            id: 3,
            value: rates[0],
        },
        bace_content::Property {
            id: 4,
            value: rates[1],
        },
        bace_content::Property {
            id: 5,
            value: rates[2],
        },
    ]);
    input.properties = EntityProperties::restore_snapshot(
        1,
        vec![(PropertyFamily::Int, 237, PropertyValue::Int(rank))],
    )
    .unwrap();
    input.combatant.set_mode(1);
    let physical = Arc::make_mut(&mut input.physical);
    physical.base_strength = 100;
    physical.base_endurance = 100;
    source.profile = input.physical.clone();
    (kernel, input)
}

fn heartbeat_fixture(rank: i32) -> (Kernel, CharacterBinding) {
    let (kernel, input) = heartbeat_input(rank, [2.; 3]);
    locomotion::admit_locomotion(kernel, input, 1.0)
}

fn pose(kernel: &mut Kernel, binding: CharacterBinding, sequence: u32, motion: u32) {
    let mut raw = locomotion::state();
    raw.forward = (motion, 0, 1.);
    let request = bace_gameplay_api::locomotion::LocomotionRequest::State(raw);
    let outcome = kernel.apply_locomotion(locomotion::command(binding, sequence, request));
    assert!(outcome.result.is_ok(), "{motion:x}: {outcome:?}");
}

fn verify_heartbeat(kernel: &mut Kernel, binding: CharacterBinding, expected: [u32; 3]) {
    let actor = binding.actor;
    let snapshot = kernel.player_world_snapshot(actor).unwrap();
    assert_eq!(snapshot.vitals.map(|pool| pool.unwrap().current), expected);
    assert!(kernel.player_world_dirty_since(actor).is_some());
    let revision = kernel.world().combatant(actor).unwrap().revision();
    for (pool, current) in [EntityVital::Health, EntityVital::Stamina, EntityVital::Mana]
        .into_iter()
        .zip(expected)
    {
        let event = kernel.take_magic_event().unwrap();
        assert!(
            matches!(event, MagicEvent::Vital {
            actor: owner, incarnation, vital, after, revision: observed, ..
        } if owner == actor && incarnation == binding.session.0 &&
            vital == pool && after == current && observed == revision),
            "{event:?}"
        );
    }
    assert!(kernel.take_magic_event().is_none());
}

// ACE 47edade3 Creature_Vitals. The admitted 100 Strength and 100 Endurance
// add 1/6 to health regeneration. Check the private events and durable snapshot
// after a real accepted rest command, then after returning to Ready.
#[test]
fn accepted_rest_modifies_all_three_pools_and_standing_stops_the_bonus() {
    for (motion, rank, expected, awake) in [
        (0x4100_0012, 2, [54, 54, 52], [56, 56, 54]),
        (0x4300_00f7, 2, [54, 54, 52], [56, 56, 54]),
        (0x4100_0013, 2, [55, 55, 52], [58, 57, 54]),
        (0x4300_013d, 2, [55, 55, 52], [58, 57, 54]),
        (0x4300_013e, 2, [55, 55, 52], [58, 57, 54]),
        (0x4300_013f, 2, [55, 55, 52], [58, 57, 54]),
        (0x4100_0014, 0, [56, 56, 52], [59, 58, 54]),
        (0x4100_0014, 1, [63, 62, 54], [66, 64, 56]),
        (0x4100_0014, 2, [70, 68, 56], [73, 70, 58]),
    ] {
        let (mut kernel, binding) = heartbeat_fixture(rank);
        kernel.step().unwrap();
        pose(&mut kernel, binding, 1, motion);
        for _ in 1..30 {
            kernel.step().unwrap();
        }
        verify_heartbeat(&mut kernel, binding, expected);
        pose(&mut kernel, binding, 2, 0x4100_0003);
        for _ in 0..30 {
            kernel.step().unwrap();
        }
        verify_heartbeat(&mut kernel, binding, awake);
    }
}

#[test]
fn full_private_queue_retries_latest_regeneration_without_reapplying_it() {
    let (mut kernel, binding) = heartbeat_fixture(0);
    // The fixture has 32 event slots. At eleven heartbeats the final mana
    // notice no longer fits. A subsequent heartbeat must coalesce per pool.
    for _ in 0..360 {
        kernel.step().unwrap();
    }
    let actor = binding.actor;
    let before = kernel.player_world_snapshot(actor).unwrap();
    assert_eq!(
        before.vitals.map(|pool| pool.unwrap().current),
        [77, 74, 74]
    );
    assert_eq!(std::iter::from_fn(|| kernel.take_magic_event()).count(), 32);
    kernel.step().unwrap();
    assert_eq!(kernel.player_world_snapshot(actor).unwrap(), before);
    verify_heartbeat(&mut kernel, binding, [77, 74, 74]);
}

#[test]
fn sleeping_with_rejuvenation_multiplies_only_stamina_and_caps_it() {
    // WCID 1 rates and a single 1.5x stamina enchantment. ACE 47edade3
    // EnchantmentManager.GetRegenerationMod selects Float, SingleStat,
    // Multiplicative and the exact vital rate key.
    let (kernel, mut input) = heartbeat_input(2, [0.3, 3., 1.]);
    input.state.enchantments = Some(
        bace_magic::EnchantmentRegistry::restore(
            32,
            0,
            vec![bace_magic::EnchantmentEntry {
                spell: 1,
                caster: 1,
                school: bace_magic::MagicSchool::Creature,
                spec: bace_magic::EnchantmentSpec {
                    category: 1,
                    power: 100,
                    duration: 60.0,
                    layer: 1,
                    stat_type: 0x5008,
                    stat_key: 4,
                    value: 1.5,
                    beneficial: true,
                    set_id: None,
                },
                start_time: 0.0,
                is_set_spell: false,
                is_level8_aura: false,
                metadata: Default::default(),
            }],
        )
        .unwrap(),
    );
    let (mut kernel, binding) = locomotion::admit_locomotion(kernel, input, 1.0);
    kernel.step().unwrap();
    pose(&mut kernel, binding, 1, 0x4100_0014);
    for _ in 1..30 {
        kernel.step().unwrap();
    }
    verify_heartbeat(&mut kernel, binding, [53, 90, 53]);
    for _ in 0..30 {
        kernel.step().unwrap();
    }
    verify_heartbeat(&mut kernel, binding, [56, 100, 56]);
}

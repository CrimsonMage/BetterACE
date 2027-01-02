use super::*;
use bace_content::{Emote, EmoteAction};
use bace_emotes::{NativeLimits, NativeProgram};
use bace_entity::{Actor, Combatant, CombatantProfile, VitalPool};
use bace_gameplay_api::{CastOrigin, CastRejection, CastRequest, NpcOperation, NpcTextKind};
use bace_geometry::{Aabb, Vec3};
use bace_magic::{MagicSchool, PreparedSpell, SpellEffect, Vital};
use bace_motion::Capabilities;
use bace_physics::{Body, SyntheticScene};

const CELL: bace_types::CellId = bace_types::CellId(0x1234_0001);
const MONSTER: EntityId = EntityId(10);
const PLAYER: EntityId = EntityId(20);

const STILL: Capabilities = Capabilities {
    speed: 0.,
    jump_impulse: 0.,
};

fn profile(player: bool) -> CombatantProfile {
    CombatantProfile {
        maximum_health: 100,
        melee_damage: 1,
        melee_range: 1.,
        attack_duration: 0.2,
        strike_offsets: vec![0.1],
        player,
    }
}

fn add_player(kernel: &mut Kernel) {
    add_combatant(kernel, PLAYER, Vec3::new(9., 8., 0.4), true);
}

fn add_combatant(kernel: &mut Kernel, actor: EntityId, position: Vec3, player: bool) {
    let body = Body::spawn(kernel.world.scene(CELL).unwrap(), position, 0.4, STILL).unwrap();
    kernel
        .world
        .insert(Actor {
            id: actor,
            cell: CELL,
            body,
        })
        .unwrap();
    let pool = VitalPool {
        maximum: 100,
        current: 100,
    };
    let mut combatant = Combatant::new(profile(player))
        .unwrap()
        .with_resources(Some(pool), Some(pool))
        .unwrap();
    if player {
        combatant.stamp_incarnation(1).unwrap();
    }
    kernel.world.register_combatant(actor, combatant).unwrap();
}

fn emote_kernel() -> Kernel {
    let mut world = World::default();
    world
        .register_scene(
            CELL,
            SyntheticScene::new(
                0.,
                Aabb::new(Vec3::new(0., 0., -1.), Vec3::new(24., 24., 6.)).unwrap(),
                vec![],
            )
            .unwrap(),
        )
        .unwrap();
    let mut kernel = Kernel::with_gameplay_limits(world, 8, 8, 64).unwrap();
    kernel.bind_transient_epoch(2).unwrap();
    kernel.seed_npc_ticket_epoch(2).unwrap();
    kernel
        .configure_npc_services_without_catalogs(
            std::sync::Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1000,
        )
        .unwrap();
    kernel
}

fn register_monster_emotes(kernel: &mut Kernel, rows: Vec<Emote>) {
    let program = NativeProgram::prepare(rows, NativeLimits::default()).unwrap();
    kernel
        .register_native_npc(MONSTER, std::sync::Arc::new(program), 0.)
        .unwrap();
}

fn encounter(rows: Vec<Emote>) -> Kernel {
    let mut kernel = emote_kernel();
    add_player(&mut kernel);
    kernel
        .spawn_npc(
            MONSTER,
            NpcBlueprint {
                cell: CELL,
                position: Vec3::new(5., 8., 0.4),
                radius: 0.4,
                capabilities: STILL,
                combat: profile(false),
                visual_range: 8.,
                think_interval: 1,
                corpse_template: 300,
                xp_override: None,
                loot: vec![],
                death_animation_ticks: 1,
                respawn_ticks: 1,
                corpse_decay_ticks: 10,
            },
        )
        .unwrap();
    register_monster_emotes(&mut kernel, rows);
    kernel
}

fn speech(category: i32, probability: f32, text: &str) -> Emote {
    Emote {
        category,
        probability,
        actions: vec![EmoteAction {
            r#type: 8,
            message: Some(text.into()),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn output(kernel: &mut Kernel) -> Option<String> {
    kernel.take_npc_notification().map(|notification| {
        assert_eq!(notification.context.source, MONSTER);
        assert_eq!(notification.context.target, Some(PLAYER));
        let NpcOperation::Text {
            kind: NpcTextKind::Say,
            text,
            ..
        } = notification.operation
        else {
            panic!("expected native Say");
        };
        text
    })
}

#[test]
fn awareness_uses_authored_chance_and_source_busy_order_once() {
    for (scream, enemy, expected) in [
        (0., 0., None),
        (0., 1., Some("enemy")),
        (1., 1., Some("wake")),
    ] {
        let mut kernel = encounter(vec![speech(18, scream, "wake"), speech(17, enemy, "enemy")]);
        for _ in 0..3 {
            assert!(kernel.step().unwrap().is_empty());
        }
        assert_eq!(output(&mut kernel).as_deref(), expected);
        assert!(output(&mut kernel).is_none());
    }
}

#[test]
fn awareness_cue_cannot_follow_a_reused_target_alias() {
    let mut kernel = encounter(vec![speech(18, 1., "stale")]);
    kernel
        .population
        .think(&mut kernel.world, &mut kernel.combat, 0, |_| false);
    let original_body = kernel.world.combatant(PLAYER).unwrap().body_guid();
    kernel.world.remove(PLAYER).unwrap();
    add_player(&mut kernel);
    let replacement = kernel.world.combatant(PLAYER).unwrap();
    assert_eq!(replacement.incarnation(), 1);
    assert_ne!(replacement.body_guid(), original_body);
    let mut rejected = Vec::new();
    kernel.deliver_monster_emotes(&mut rejected);
    assert!(rejected.is_empty());
    assert!(kernel.step_native_npcs().is_empty());
    assert!(output(&mut kernel).is_none());
}

#[test]
fn survived_damage_uses_health_bounds_before_critical_fallback() {
    let mut wounded = speech(15, 1., "wounded");
    wounded.min_health = Some(0.2);
    wounded.max_health = Some(0.5);
    let mut kernel = encounter(vec![wounded, speech(20, 1., "critical")]);
    for (amount, expected) in [(15, "critical"), (35, "wounded")] {
        let applied = kernel.world.damage_from(MONSTER, PLAYER, amount).unwrap();
        let monster = kernel.world.combatant(MONSTER).unwrap();
        let impact = crate::CombatEvent::Damage {
            attacker: Some(PLAYER),
            target: MONSTER,
            target_incarnation: monster.incarnation(),
            amount: applied,
            current: monster.health(),
            maximum: monster.profile().maximum_health,
            death_blow: Some(crate::DeathBlow {
                damage_type: 1,
                critical: true,
            }),
            killed: false,
            revision: monster.revision(),
        };
        assert!(kernel.population.ingest(
            impact,
            &kernel.world,
            &mut kernel.characters,
            kernel.tick,
            (false, false),
            |_| false
        ));
        let mut rejected = Vec::new();
        kernel.deliver_monster_emotes(&mut rejected);
        assert!(rejected.is_empty());
        assert!(kernel.step_native_npcs().is_empty());
        assert_eq!(output(&mut kernel).as_deref(), Some(expected));
        assert!(output(&mut kernel).is_none());
    }
}

#[test]
fn direct_spell_emote_requires_a_real_resist_and_the_original_caster_body() {
    // With Life skill 1000, defense 5000 always resists at f32 draw precision.
    // Combat::spell_permission rejects lifestone protection at admission,
    // before any resistance roll, spell effect or creature cue.
    for (defense, protected, replace_caster, resisted, expected) in [
        (5000, false, false, true, Some("resisted")),
        (5000, false, true, true, None),
        (0, true, false, false, None),
        (0, false, false, false, None),
    ] {
        let mut kernel = emote_kernel();
        add_player(&mut kernel);
        add_combatant(&mut kernel, MONSTER, Vec3::new(5., 8., 0.4), false);
        register_monster_emotes(&mut kernel, vec![speech(21, 1., "resisted")]);
        kernel
            .configure_magic_random(bace_random::RandomRoot::new([7; 32], 1).unwrap())
            .unwrap();
        for (actor, player, magic_defense) in [(PLAYER, true, 0), (MONSTER, false, defense)] {
            kernel
                .register_magic_caster(
                    actor,
                    crate::MagicCaster {
                        player,
                        known_spells: [100].into_iter().collect(),
                        school_skills: [1000; 5],
                        magic_defense,
                        mana_conversion: 0,
                        components_required: false,
                        safe_components: false,
                    },
                )
                .unwrap();
        }
        kernel
            .world
            .combatant_mut(MONSTER)
            .unwrap()
            .set_lifestone_protected(protected);
        kernel
            .register_magic_spell(crate::PreparedMagicSpell {
                spell: PreparedSpell {
                    id: 100,
                    school: MagicSchool::Life,
                    power: 1,
                    base_mana: 0,
                    range_constant: 30.,
                    range_per_skill: 0.,
                    harmful: true,
                    resistable: true,
                    effect: SpellEffect::Boost {
                        vital: Vital::Health,
                        minimum: -5,
                        maximum: -5,
                    },
                },
                gestures: vec![],
                components: vec![],
                component_modifiers: vec![],
                component_loss: 0.,
                fast_resistable_pk_spell: false,
            })
            .unwrap();
        let admission = kernel.magic.apply_origin(
            CastOrigin::Emote {
                actor: PLAYER,
                event: 1,
                instant: true,
            },
            CastRequest::Targeted {
                target: MONSTER,
                spell: 100,
            },
            &mut kernel.world,
            0.,
            &kernel.combat,
            &kernel.fellowships,
            None,
        );
        if protected {
            assert!(matches!(admission, Err(CastRejection::InvalidTarget)));
        } else {
            admission.unwrap();
        }
        assert_eq!(
            std::iter::from_fn(|| kernel.take_magic_event()).any(|event| matches!(
                event,
                crate::MagicEvent::TargetRejected {
                    actor: PLAYER,
                    target: MONSTER,
                    reason: CastRejection::Resisted,
                    ..
                }
            )),
            resisted,
        );
        assert_eq!(
            kernel.world.combatant(MONSTER).unwrap().health(),
            if protected || resisted { 100 } else { 95 },
        );
        if replace_caster {
            kernel.world.remove(PLAYER).unwrap();
            add_player(&mut kernel);
        }
        for _ in 0..2 {
            assert!(kernel.step().unwrap().is_empty());
        }
        assert_eq!(output(&mut kernel).as_deref(), expected);
        assert!(output(&mut kernel).is_none());
    }
}

fn pulse_text(kernel: &mut Kernel) -> Option<String> {
    kernel.take_npc_notification().map(|message| {
        assert_eq!(message.context.source, MONSTER);
        assert_eq!(message.context.target, None);
        let NpcOperation::Text { text, .. } = message.operation else {
            panic!("expected a targetless message");
        };
        text
    })
}

#[test]
fn heartbeat_filters_current_motion_and_never_catches_up_missed_ticks() {
    let mut wrong = speech(5, 1., "wrong");
    wrong.style = Some(0x8000_003d);
    let mut idle = speech(5, 1., "idle");
    idle.style = Some(0x8000_0000);
    idle.substyle = Some(0x4100_0003);
    let mut kernel = encounter(vec![wrong, idle]);
    let mut times = vec![];
    for tick in 0..450 {
        kernel.tick = tick;
        assert_eq!(kernel.step_native_npcs(), vec![]);
        if let Some(text) = pulse_text(&mut kernel) {
            assert_eq!(text, "idle");
            times.push(tick);
        }
    }
    assert_eq!(times.len(), 3);
    assert_eq!(times[1] - times[0], 150);
    assert_eq!(times[2] - times[1], 150);
    kernel.tick = 1200;
    assert_eq!(kernel.step_native_npcs(), vec![]);
    assert_eq!(pulse_text(&mut kernel).as_deref(), Some("idle"));
    assert_eq!(kernel.step_native_npcs(), vec![]);
    assert_eq!(pulse_text(&mut kernel), None);
}

#[test]
fn heartbeat_skips_awake_players_and_disabled_intervals() {
    let mut kernel = encounter(vec![speech(5, 1., "asleep")]);
    kernel.step().unwrap();
    kernel.tick = 200;
    assert!(kernel.step_native_npcs().is_empty());
    assert_eq!(pulse_text(&mut kernel), None);
    for (player, seconds, expected) in [(true, 1., 0), (false, 0., 0), (false, 1., 10)] {
        use bace_entity::{EntityProperties, PropertyFamily, PropertyValue};
        let mut kernel = emote_kernel();
        add_combatant(&mut kernel, MONSTER, Vec3::new(9., 8., 0.4), player);
        let mut props = EntityProperties::new(1).unwrap();
        props
            .adopt(
                props
                    .propose(
                        PropertyFamily::Float,
                        1,
                        Some(PropertyValue::Float(seconds)),
                    )
                    .unwrap(),
            )
            .unwrap();
        kernel.world.register_properties(MONSTER, props).unwrap();
        register_monster_emotes(&mut kernel, vec![speech(5, 1., "idle")]);
        let mut count = 0;
        for tick in 0..450 {
            kernel.tick = tick;
            assert_eq!(kernel.step_native_npcs(), vec![]);
            if pulse_text(&mut kernel).is_some() && tick >= 150 {
                count += 1;
            }
        }
        assert_eq!(count, expected);
    }
}

#[test]
fn generation_requires_a_fresh_birth_and_waits_for_recovery_once() {
    let mut kernel = encounter(vec![speech(9, 1., "born")]);
    assert_eq!(kernel.step_native_npcs(), vec![]);
    assert_eq!(pulse_text(&mut kernel), None);
    kernel.npcs.hold_recovery(MONSTER).unwrap();
    kernel.npcs.queue_generation(MONSTER);
    assert_eq!(kernel.step_native_npcs(), vec![]);
    assert_eq!(pulse_text(&mut kernel), None);
    kernel.npcs.acknowledge_recovery_ready(MONSTER, 0).unwrap();
    assert_eq!(kernel.step_native_npcs(), vec![]);
    assert_eq!(pulse_text(&mut kernel).as_deref(), Some("born"));
    kernel.tick = 1000;
    assert_eq!(kernel.step_native_npcs(), vec![]);
    assert_eq!(pulse_text(&mut kernel), None);
}

#[test]
fn attack_taunt_is_only_started_by_an_accepted_attack() {
    let mut kernel = encounter(vec![speech(14, 1., "attacking")]);
    // Four metres is outside the melee reach of this stationary attacker.
    for _ in 0..3 {
        assert!(kernel.step().unwrap().is_empty());
        assert_eq!(output(&mut kernel), None);
    }
    kernel
        .world
        .teleport(PLAYER, CELL, Vec3::new(6., 8., 0.4))
        .unwrap();
    for _ in 0..3 {
        assert!(kernel.step().unwrap().is_empty());
    }
    assert_eq!(output(&mut kernel).as_deref(), Some("attacking"));
    assert_eq!(output(&mut kernel), None);
}

#[test]
fn only_death_cues_accept_a_dead_body_and_a_recycled_alias_never_receives_one() {
    for (dead, category) in [(MONSTER, 3), (PLAYER, 16)] {
        for replace in [false, true] {
            let mut kernel = encounter(vec![
                speech(14, 1., "attack"),
                speech(category, 1., "farewell"),
            ]);
            kernel
                .population
                .record_attack(&kernel.world, MONSTER, PLAYER);
            kernel
                .world
                .combatant_mut(dead)
                .unwrap()
                .damage(100)
                .unwrap();
            if dead == MONSTER {
                let epoch = kernel.world.combatant(MONSTER).unwrap().incarnation();
                kernel.population.record_monster_death(
                    &kernel.world,
                    MONSTER,
                    epoch.wrapping_add(1),
                    Some(PLAYER),
                );
                kernel
                    .population
                    .record_monster_death(&kernel.world, MONSTER, epoch, Some(PLAYER));
            } else {
                kernel
                    .population
                    .record_kill_player(&kernel.world, MONSTER, PLAYER);
            }
            if replace {
                kernel.world.remove(PLAYER).unwrap();
                add_player(&mut kernel);
                if dead == PLAYER {
                    kernel
                        .world
                        .combatant_mut(PLAYER)
                        .unwrap()
                        .damage(100)
                        .unwrap();
                }
            }
            let mut rejected = vec![];
            kernel.deliver_monster_emotes(&mut rejected);
            assert!(rejected.is_empty());
            assert!(kernel.step_native_npcs().is_empty());
            assert_eq!(
                output(&mut kernel).as_deref(),
                (!replace).then_some("farewell")
            );
            assert_eq!(output(&mut kernel), None);
        }
    }
}

#[test]
fn death_without_an_attacker_starts_a_targetless_script() {
    let mut kernel = encounter(vec![speech(3, 1., "no killer")]);
    let state = kernel.world.combatant_mut(MONSTER).unwrap();
    state.damage(100).unwrap();
    let epoch = state.incarnation();
    kernel
        .population
        .record_monster_death(&kernel.world, MONSTER, epoch, None);
    let mut rejected = vec![];
    kernel.deliver_monster_emotes(&mut rejected);
    assert!(rejected.is_empty());
    assert!(kernel.step_native_npcs().is_empty());
    assert_eq!(pulse_text(&mut kernel).as_deref(), Some("no killer"));
}

// Patches v0.9.295 WCID 70820, generation row 150321 and rotation rows
// 150322–150336. One branch is sufficient for deterministic reselection.
fn rotating_event(extra_effect: bool) -> Kernel {
    let mut kernel = emote_kernel();
    let events = bace_world_events::Events::prepare(
        vec![bace_world_events::EventDefinition {
            name: "statue".into(),
            state: bace_world_events::EventState::Off,
            start: -1,
            end: -1,
        }],
        false,
    )
    .unwrap();
    kernel
        .configure_npc_services(
            std::sync::Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1000,
            vec![],
            events,
        )
        .unwrap();
    add_combatant(&mut kernel, MONSTER, Vec3::new(9., 8., 0.4), false);
    let jump = EmoteAction {
        r#type: 67,
        message: Some("choose".into()),
        ..Default::default()
    };
    let mut branch = Emote {
        category: 32,
        probability: 1.,
        quest: Some("choose".into()),
        actions: vec![
            EmoteAction {
                r#type: 23,
                message: Some("statue".into()),
                ..Default::default()
            },
            EmoteAction {
                r#type: 24,
                message: Some("statue".into()),
                delay: 900.,
                ..Default::default()
            },
            jump.clone(),
        ],
        ..Default::default()
    };
    if extra_effect {
        branch.actions.insert(
            2,
            EmoteAction {
                r#type: 3,
                weenie_class_id: Some(10),
                stack_size: Some(1),
                ..Default::default()
            },
        );
    }
    register_monster_emotes(
        &mut kernel,
        vec![
            Emote {
                category: 9,
                probability: 1.,
                actions: vec![jump],
                ..Default::default()
            },
            branch,
        ],
    );
    kernel.npcs.queue_generation(MONSTER);
    assert!(kernel.step_native_npcs().is_empty());
    assert!(statue_started(&mut kernel));
    assert!(!kernel.npcs.can_retire_idle_source(MONSTER));
    kernel
}

fn statue_started(kernel: &mut Kernel) -> bool {
    matches!(
        kernel.npcs.generator_event("statue", 1000).unwrap(),
        bace_gameplay_api::GeneratorEventState::Available { started: true, .. }
    )
}

#[test]
fn shutdown_finishes_autonomous_event_rotation_without_waiting_for_its_timer() {
    let mut kernel = rotating_event(false);
    // Normal operation reaches StopEvent and chooses another statue.
    kernel.tick = 27000;
    assert!(kernel.step_native_npcs().is_empty());
    assert!(statue_started(&mut kernel));
    assert!(!kernel.npcs.can_retire_idle_source(MONSTER));
    kernel.quiesce_regions().unwrap();
    assert!(kernel.step_native_npcs().is_empty());
    assert!(!statue_started(&mut kernel));
    assert!(kernel.npcs.can_retire_idle_source(MONSTER));
    kernel.tick = 54000;
    assert!(kernel.step_native_npcs().is_empty());
    assert!(!statue_started(&mut kernel));
    kernel.npcs.retire_idle_source(MONSTER).unwrap();
    kernel.npcs.discard_idle_sources().unwrap();
}

#[test]
fn shutdown_retains_delayed_event_work_with_a_give_continuation() {
    let mut kernel = rotating_event(true);
    kernel.quiesce_regions().unwrap();
    assert!(kernel.step_native_npcs().is_empty());
    assert!(statue_started(&mut kernel));
    assert!(!kernel.npcs.can_retire_idle_source(MONSTER));
}

// Patches v0.9.295 WCID 73224, rows 151732–151741. The initial
// Motion is a journaled service. StopEvent and Goto are local VM steps.
#[test]
fn shutdown_defers_an_unselected_raid_and_preserves_the_motion_checkpoint() {
    let mut kernel = emote_kernel();
    add_combatant(&mut kernel, MONSTER, Vec3::new(9., 8., 0.4), false);
    let action = |code, name: &str| EmoteAction {
        r#type: code,
        message: Some(name.into()),
        ..Default::default()
    };
    register_monster_emotes(
        &mut kernel,
        vec![
            Emote {
                category: 9,
                probability: 1.,
                actions: vec![
                    EmoteAction {
                        r#type: 5,
                        motion: Some(318767239),
                        extent: 1.,
                        delay: 5.,
                        ..Default::default()
                    },
                    action(24, "Tufa"),
                    action(24, "Yaraq"),
                    EmoteAction {
                        delay: 900.,
                        ..action(67, "ChooseTown")
                    },
                ],
                ..Default::default()
            },
            Emote {
                category: 32,
                probability: 1.,
                quest: Some("ChooseTown".into()),
                actions: vec![
                    action(16, "A raid!"),
                    action(23, "Tufa"),
                    EmoteAction {
                        r#type: 77,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ],
    );
    kernel.npcs.queue_generation(MONSTER);
    assert!(kernel.step_native_npcs().is_empty());
    kernel.tick = 150;
    assert!(kernel.step_native_npcs().is_empty());
    let motion = kernel.take_npc_proposal().unwrap();
    kernel.quiesce_regions().unwrap();
    assert!(kernel.step_native_npcs().is_empty());
    assert_eq!(kernel.npc_pending_service(motion.ticket), Some(&motion));
    kernel
        .complete_npc_service(
            &motion,
            bace_gameplay_api::NpcCompletion::Applied { post_delay: 0. },
        )
        .unwrap();
    for _ in 0..2 {
        kernel.tick += 1;
        assert!(kernel.step_native_npcs().is_empty());
    }
    let snapshot = kernel
        .npcs
        .freeze_idle(MONSTER, motion.ticket, kernel.tick)
        .unwrap();
    assert!(snapshot.vm.work.is_empty());
    kernel
        .npcs
        .release_idle(MONSTER, motion.ticket, kernel.tick)
        .unwrap();
    assert!(!kernel.npcs.can_retire_idle_source(MONSTER));
    kernel.npcs.mark_checkpoint_complete(MONSTER);
    assert!(kernel.npcs.can_retire_idle_source(MONSTER));
    kernel.tick = 28000;
    assert!(kernel.step_native_npcs().is_empty());
    assert!(kernel.take_npc_proposal().is_none());
    assert!(kernel.take_npc_notification().is_none());
    kernel.npcs.retire_idle_source(MONSTER).unwrap();
    kernel.npcs.discard_idle_sources().unwrap();
}

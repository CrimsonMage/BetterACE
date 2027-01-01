//! ACE 47edade3 WorldObject_Use.OnActivate and EmoteManager.ExecuteEmoteSet.
//! 0x10012 is the authored response of Shadowy Statue of the Hopeslayer, 34572.
use super::*;
use bace_character::{CharacterProgression, ProgressionTables, RankTable};
use bace_content::{Emote, EmoteAction};
use bace_entity::{PropertyFamily as F, PropertyValue as V};
use bace_gameplay_api::{
    ActionContext, CharacterBinding, NpcFailure as E, NpcOperation as Op, NpcTextKind, SessionId,
};
use bace_types::AccountId;

fn player(kernel: &mut Kernel) -> ActionContext {
    let table = RankTable::new(&[0, 10, 100]).unwrap();
    let character = CharacterProgression::new(
        &[],
        Arc::new(ProgressionTables {
            attributes: table.clone(),
            vitals: table.clone(),
            trained_skills: table.clone(),
            specialized_skills: table,
        }),
        100,
        0,
    )
    .unwrap();
    let actor = EntityId(1);
    let account = AccountId(1);
    let session = SessionId(1);
    kernel
        .register_character(
            CharacterBinding {
                actor,
                account,
                session,
            },
            character,
        )
        .unwrap();
    ActionContext {
        actor,
        account,
        session,
        sequence: 1,
    }
}

fn script(kernel: &mut Kernel, id: EntityId, response: i32, activation: f32, usable: i32) {
    let set = |category: i32, probability: f32| Emote {
        category,
        probability,
        actions: vec![EmoteAction {
            r#type: 9,
            sound: Some(category as u32),
            ..Default::default()
        }],
        ..Default::default()
    };
    let program = bace_emotes::NativeProgram::prepare(
        vec![set(7, 1.), set(8, activation)],
        Default::default(),
    )
    .unwrap();
    let properties = EntityProperties::restore_snapshot(
        1,
        vec![
            (F::Int, 16, V::Int(usable)),
            (F::Int, 83, V::Int(response)),
            (F::String, 17, V::String("A voice calls.".into())),
            (F::Float, 11, V::Float(1.)),
        ],
    )
    .unwrap();
    kernel
        .register_native_npc_with_properties(id, Arc::new(program), 3., properties)
        .unwrap();
}

fn generator(kernel: &mut Kernel, id: EntityId) {
    let mut def = generator_fixture::definition();
    def.identity.entity = id;
    def.location.cell = 1;
    def.initial_count = 0;
    def.activation_response = 0x10012;
    def.profiles[0].where_create = 8;
    kernel
        .configure_generators(
            Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            0,
            true,
        )
        .unwrap();
    kernel.register_generator(Arc::new(def)).unwrap();
}

fn direct(kernel: &mut Kernel, response: i32, usable: i32) -> ActionContext {
    let context = player(kernel);
    kernel.seed_npc_ticket_epoch(1).unwrap();
    kernel
        .configure_npc_services_without_catalogs(
            Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1,
        )
        .unwrap();
    script(kernel, EntityId(2), response, 1., usable);
    context
}

#[test]
fn linked_emote_first_holds_the_manager_and_use_runs_only_after_a_miss() {
    for (chance, sound) in [(1., 8), (0., 7)] {
        let (mut kernel, pending) = fixture();
        let target = EntityId(1);
        let proposal = start_activation(&mut kernel, pending, Some(target));
        script(&mut kernel, target, 0x802, chance, 0x20);
        kernel.apply_npc_generate(&proposal).unwrap();
        kernel.step().unwrap();
        assert_eq!(
            kernel.take_npc_notification().unwrap().operation,
            Op::Sound(sound)
        );
        assert!(kernel.take_npc_notification().is_none());
        assert!(kernel.apply_npc_generate(&proposal).is_err());
    }
}

#[test]
fn player_generates_and_gets_private_talk_and_a_single_use_chain() {
    let (mut kernel, _) = fixture();
    let ctx = direct(&mut kernel, 0x10012, 0x30);
    let id = EntityId(2);
    generator(&mut kernel, id);
    assert_eq!(kernel.use_native_npc(ctx, id, [1; 16], 1), Ok(true));
    let talk = kernel.take_npc_notification().unwrap();
    assert_eq!(talk.context.target, Some(ctx.actor));
    assert_eq!(talk.context.source, id);
    assert_eq!(
        talk.operation,
        Op::Text {
            kind: NpcTextKind::Direct,
            text: "A voice calls.".into(),
            extent: 1.
        }
    );
    assert_eq!(kernel.generators.machines[&id].pending(), 1);
    assert!(kernel.use_native_npc(ctx, id, [2; 16], 2).is_err());
    kernel.step().unwrap();
    assert_eq!(
        kernel.take_npc_notification().unwrap().operation,
        Op::Sound(7)
    );
    assert!(kernel.take_npc_notification().is_none());
}

#[test]
fn missing_generator_unknown_flag_and_pressure_plate_use_cannot_run_a_partial_chain() {
    for (flags, usable, error) in [
        (0x10012, 0x30, E::MissingContent),
        (0x1012, 0x30, E::Unsupported),
        (0x10010, 1, E::InvalidInput),
    ] {
        let (mut kernel, _) = fixture();
        let ctx = direct(&mut kernel, flags, usable);
        assert_eq!(
            kernel.use_native_npc(ctx, EntityId(2), [1; 16], 1),
            Err(error)
        );
        kernel.step().unwrap();
        assert!(kernel.take_npc_notification().is_none());
    }
}

#[test]
fn player_activation_uses_category_eight_and_enforces_reset_deadline() {
    let (mut kernel, _) = fixture();
    let mut ctx = direct(&mut kernel, 0x800, 0x30);
    let id = EntityId(2);
    assert_eq!(kernel.use_native_npc(ctx, id, [1; 16], 1), Ok(true));
    kernel.step().unwrap();
    assert_eq!(
        kernel.take_npc_notification().unwrap().operation,
        Op::Sound(8)
    );
    ctx.sequence += 1;
    assert_eq!(kernel.use_native_npc(ctx, id, [2; 16], 2), Err(E::Conflict));
    for _ in 1..30 {
        kernel.step().unwrap();
    }
    ctx.sequence += 1;
    assert_eq!(kernel.use_native_npc(ctx, id, [3; 16], 3), Ok(true));
}

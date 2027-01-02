use super::*;
use crate::kernel::magic_components_fixture::{component_kernel, context};
use bace_gameplay_api::SessionId;

const BOARD: EntityId = EntityId(2);
const JOIN: ChessRequest = ChessRequest::Join {
    board: BOARD,
    via_use: true,
};

fn player() -> CharacterBinding {
    let c = context(1);
    CharacterBinding {
        actor: c.actor,
        session: c.session,
        account: c.account,
    }
}
fn ready() -> Kernel {
    let mut k = component_kernel(16);
    k.register_character_ui(
        player(),
        crate::OwnedUiState {
            state: Default::default(),
            known_spells: vec![],
            component_templates: vec![],
            entered: true,
        },
    )
    .unwrap();
    k
}
fn join(k: &mut Kernel, seq: u32) -> u64 {
    k.handle_chess(ChessCommand::Action(context(seq), JOIN));
    match k.take_chess_event() {
        Some(ChessEvent::Prepare {
            board: BOARD,
            token,
            ..
        }) => token,
        other => panic!("unexpected seat outcome {other:?}"),
    }
}
fn supply(k: &mut Kernel, token: u64, ai_delay: u16) {
    k.handle_chess(ChessCommand::Prepared {
        board: BOARD,
        token,
        ai_delay,
        ids: Some(std::array::from_fn(|i| EntityId(i as u32 + 101))),
    });
}

#[test]
fn stale_session_replayed_request_and_canceled_worker_cannot_enter() {
    let mut k = ready();
    let mut other = context(1);
    other.session = SessionId(99);
    k.handle_chess(ChessCommand::Action(other, JOIN));
    assert!(!k.has_chess_work());
    let token = join(&mut k, 1);
    k.handle_chess(ChessCommand::Action(context(1), ChessRequest::Quit));
    assert!(k.peek_chess_event().is_none());
    assert!(k.leave_chess(player()));
    assert!(matches!(
        k.take_chess_event(),
        Some(ChessEvent::Notify {
            message: ChessNotice::Join(-1, true),
            ..
        })
    ));
    let next = join(&mut k, 2);
    assert_ne!(next, token);
    supply(&mut k, token, 0);
    assert!(matches!(
        k.take_chess_event(),
        Some(ChessEvent::Retire { .. })
    ));
    assert!(k.chess.pieces.is_empty());
    k.prepared_chess(BOARD, next, 0, None);
    assert!(k.chess.tables.is_empty());
    assert!(k.chess.players.is_empty());
    assert_eq!(k.character_ui(player().actor).unwrap().chess, [None; 4]);
}
#[test]
fn board_visibility_ai_and_reserved_result_recovery() {
    let mut k = ready();
    let token = join(&mut k, 1);
    supply(&mut k, token, 1);
    assert_eq!(k.chess.pieces.len(), 16);
    let mut targets = vec![];
    assert!(k.chess.include_pieces(&mut targets, 64));
    assert!(targets.is_empty());
    targets.push(VisibilityCandidate {
        entity: BOARD,
        distance_squared: 25.,
    });
    assert!(k.chess.include_pieces(&mut targets, 64));
    assert_eq!(targets.len(), 17);
    let pawn = EntityId(113);
    let view = k.chess.view(&k.world, pawn).unwrap().unwrap();
    assert_eq!(view.position, [0.5, 2.5, 0.5]);
    k.tick = 29;
    k.step_chess();
    assert_eq!(k.chess.pieces.len(), 16);
    k.tick = 30;
    k.step_chess();
    assert_eq!(k.chess.pieces.len(), 32);
    k.handle_chess(ChessCommand::Action(
        context(2),
        ChessRequest::Move {
            from: [4, 1],
            to: [4, 3],
        },
    ));
    assert_eq!(
        k.chess.view(&k.world, pawn).unwrap().unwrap().position,
        [0.5, 4.5, 0.5]
    );
    k.step_chess();
    assert_eq!(k.chess.tables[&BOARD].game.turn(), Color::White);
    let old = k.character(player().actor).unwrap().revision();
    k.characters.reserve_death(player().actor, 42).unwrap();
    assert!(!k.leave_chess(player()));
    assert_eq!(k.character(player().actor).unwrap().revision(), old);
    k.characters.release_death(player().actor, 42).unwrap();
    k.step_chess();
    k.step_chess();
    assert_eq!(k.character(player().actor).unwrap().revision(), old + 1);
    assert_eq!(
        k.character_ui(player().actor).unwrap().chess,
        [Some(1375), Some(1), None, Some(1)]
    );
    assert!(k.chess.pieces.is_empty());
    assert!(k.chess.players.is_empty());
}
#[test]
fn waiting_player_leash_and_invisible_board_rejection() {
    let mut k = ready();
    let actor = player().actor;
    let teleport = |k: &mut Kernel, x: f32| {
        k.world
            .teleport(actor, CellId(1), Vec3::new(x, 5., 0.5))
            .unwrap()
    };
    teleport(&mut k, 98.);
    k.handle_chess(ChessCommand::Action(context(1), JOIN));
    assert!(matches!(
        k.take_chess_event(),
        Some(ChessEvent::Notify {
            message: ChessNotice::Join(-1, true),
            ..
        })
    ));
    teleport(&mut k, 5.);
    let token = join(&mut k, 2);
    supply(&mut k, token, 0);
    teleport(&mut k, 40.);
    k.tick = RANGE_TICKS;
    k.step_chess();
    assert_eq!(k.chess.tables.len(), 1);
    teleport(&mut k, 40.5);
    k.tick = 2 * RANGE_TICKS;
    k.step_chess();
    assert!(k.chess.tables.is_empty());
    assert_eq!(k.character_ui(actor).unwrap().chess, [None; 4]);
}

#[test]
fn teleport_during_preparation_retires_pieces_without_starting_game() {
    let mut k = ready();
    let token = join(&mut k, 1);
    k.world
        .teleport(player().actor, CellId(1), Vec3::new(18., 5., 0.5))
        .unwrap();
    supply(&mut k, token, 1);
    assert!(matches!(
        k.take_chess_event(),
        Some(ChessEvent::Retire { .. })
    ));
    assert!(matches!(
        k.take_chess_event(),
        Some(ChessEvent::Notify {
            message: ChessNotice::Join(-1, true),
            ..
        })
    ));
    assert!(!k.has_chess_work());
    assert!(k.chess.players.is_empty());
}

use bace_activities::chess::{ChessMatch, Color, Kind, Outcome, Turn, initial_pieces};
use std::collections::BTreeSet;

fn play(game: &mut ChessMatch, m: &str) -> Result<Turn, i32> {
    let bytes = m.as_bytes();
    let square = |i: usize| [i32::from(bytes[i] - b'a'), i32::from(bytes[i + 1] - b'1')];
    game.play(game.player(game.turn()).unwrap(), square(0), square(2))
}

fn position(moves: &str) -> ChessMatch {
    let mut game = ChessMatch::default();
    assert_eq!(game.join(1), Some(Color::White));
    assert_eq!(game.join(2), Some(Color::Black));
    for m in moves.split_whitespace() {
        play(&mut game, m).unwrap_or_else(|e| panic!("{m}: {e}"));
    }
    game
}

#[test]
fn admission_requires_distinct_players_and_exposes_only_joined_pieces() {
    let mut game = ChessMatch::default();
    assert_eq!(game.pieces().count(), 0);
    assert!(!game.join_ai());
    assert_eq!(game.join(0), None);
    assert_eq!(game.join(1), Some(Color::White));
    assert_eq!(game.join(1), None);
    assert!(!game.started());
    assert_eq!(game.pieces().count(), 16);
    assert!(game.pieces().all(|p| p.color == Color::White));
    assert_eq!(game.play(1, [4, 1], [4, 3]), Err(-2));
    assert!(!game.stalemate(1, true));
    assert_eq!(game.join(2), Some(Color::Black));
    assert_eq!(game.join(3), None);
    assert!(!game.join_ai());
    assert!(game.started());
    assert!(game.pieces().eq(initial_pieces()));
    assert_eq!(
        game.pieces().map(|p| p.id).collect::<BTreeSet<_>>(),
        (0..32).collect()
    );
    assert_eq!(
        game.pieces().map(|p| p.wcid()).collect::<BTreeSet<_>>(),
        (14342..=14347).chain(14404..=14409).collect()
    );
    assert_eq!(
        game.pieces()
            .filter(|p| p.template() == "mosswartpawn")
            .count(),
        8
    );
    assert_eq!(game.play(3, [4, 1], [4, 3]), Err(-2));
    assert_eq!(game.quit(3), None);
    assert!(!game.stalemate(3, true));
    assert_eq!(game.ai_move(), None);
}

#[test]
fn resignation_and_waiting_cancellation_finish_only_once() {
    let mut game = ChessMatch::default();
    game.join(1).unwrap();
    assert_eq!(game.quit(1), Some(Outcome::Aborted));
    assert_eq!(game.quit(1), None);
    assert_eq!(game.join(2), None);
    assert!(!game.join_ai());
    assert_eq!(Outcome::Aborted.ranks(1450, 1400), [1450, 1400]);
    let mut active = position("e2e4");
    assert_eq!(active.quit(2), Some(Outcome::White));
    assert_eq!(active.quit(1), None);
    assert_eq!(active.play(2, [4, 6], [4, 4]), Err(-2));
    assert_eq!(active.player(Color::White), Some(1));
    assert_eq!(active.player(Color::Black), Some(2));
    assert!(!active.started());
}

#[test]
fn a_draw_requires_both_current_offers() {
    let mut game = position("");
    assert!(game.stalemate(1, true));
    assert!(game.stalemate(1, false));
    assert!(game.stalemate(2, true));
    assert_eq!(game.outcome(), None);
    assert!(game.stalemate(1, true));
    assert_eq!(game.outcome(), Some(Outcome::Draw));
    assert!(!game.stalemate(2, false));
    assert_eq!(Outcome::Draw.ranks(1400, 1450), [1400, 1450]);
}

#[test]
fn computer_moves_only_for_its_own_seat_and_is_replayable() {
    let mut game = ChessMatch::default();
    game.join(7).unwrap();
    assert!(game.join_ai());
    assert_eq!(game.player(Color::Black), Some(0));
    assert_eq!(game.ai_move(), None);
    play(&mut game, "d2d4").unwrap();
    let mut clone = game.clone();
    assert_eq!(game.play(0, [4, 6], [4, 4]), Err(-2));
    assert_eq!(game.quit(0), None);
    assert!(!game.stalemate(0, true));
    let first = game.ai_move().unwrap();
    assert_eq!(first.piece.color, Color::Black);
    assert_eq!(clone.ai_move(), Some(first));
    assert_eq!(clone, game);
    assert_eq!(game.ai_move(), None);
    assert_eq!(game.quit(7), Some(Outcome::Black));
}

#[test]
fn capture_and_promotion_keep_slot_identity() {
    let mut game = position("a2a4 h7h5 a4a5 h5h4 a5a6 h4h3 a6b7 h3g2");
    let turn = play(&mut game, "b7a8").unwrap();
    assert_eq!(turn.result, 0x1002);
    assert_eq!(turn.piece.kind, Kind::Queen);
    assert_eq!(turn.piece.id, 8);
    assert_eq!(turn.piece.wcid(), 14346);
    let captured = turn.captured.unwrap();
    assert_eq!(captured.id, 16);
    assert_eq!(captured.kind, Kind::Rook);
    assert_eq!(game.pieces().count(), 29);
    assert!(!game.pieces().any(|p| p.id == captured.id));
}

#[test]
fn en_passant_identifies_displaced_victim_and_expires_after_one_reply() {
    let mut game = position("e2e4 a7a6 e4e5 d7d5");
    let turn = play(&mut game, "e5d6").unwrap();
    assert_eq!(turn.captured.unwrap().pos, [3, 4]);
    assert_eq!(turn.piece.pos, [3, 5]);
    assert_eq!(turn.result, 2);
    let mut late = position("e2e4 a7a6 e4e5 d7d5 b1c3 b8c6");
    let before = late.clone();
    assert_eq!(play(&mut late, "e5d6"), Err(-1));
    assert_eq!(before, late);
}

#[test]
fn castling_moves_the_rook_and_respects_transit_attacks_and_lost_rights() {
    let mut game = position("g2g3 b7b6 g1f3 c8a6 f1g2 e7e6 e2e3 d7d6");
    let before = game.clone();
    assert_eq!(play(&mut game, "e1g1"), Err(-1));
    assert_eq!(game, before);
    let mut ready = position("g2g3 a7a6 g1f3 a6a5 f1g2 b7b6");
    let mut moved = ready.clone();
    for m in ["h1g1", "b6b5", "g1h1", "h7h6"] {
        play(&mut moved, m).unwrap();
    }
    assert_eq!(play(&mut moved, "e1g1"), Err(-1));
    let result = play(&mut ready, "e1g1").unwrap();
    let rook = result.rook.unwrap();
    assert_eq!((rook.kind, rook.pos, rook.id), (Kind::Rook, [5, 0], 7));
    assert_eq!(result.piece.pos, [6, 0]);
}

#[test]
fn self_check_is_rejected_and_mate_resolves_without_waiting_for_resignation() {
    let mut game = position("e2e4 f7f6 d1h5");
    let before = game.clone();
    assert_eq!(play(&mut game, "a7a6"), Err(-106));
    assert_eq!(before, game);
    play(&mut game, "g7g6").unwrap();
    let mut mate = position("f2f3 e7e5 g2g4");
    assert_eq!(play(&mut mate, "d8h4").unwrap().result, 0x0c01);
    assert_eq!(mate.outcome(), Some(Outcome::Black));
    assert_eq!(play(&mut mate, "e2e4"), Err(-2));
}

#[test]
fn no_legal_reply_without_check_is_drawn() {
    let mut game = position(
        "e2e3 a7a5 d1h5 a8a6 h5a5 h7h5 a5c7 a6h6 h2h4 f7f6 c7d7 e8f7 d7b7 d8d3 b7b8 d3h7 b8c8 f7g6",
    );
    assert_eq!(play(&mut game, "c8e6").unwrap().result, 1);
    assert_eq!(game.outcome(), Some(Outcome::Draw));
}

#[test]
fn en_passant_cannot_expose_the_king_to_a_sliding_attack() {
    // The black queen on e7 pins the e5 pawn on the now open e-file.
    let mut game =
        position("e2e4 a7a6 e4e5 a6a5 b1c3 b7b6 c3d5 b6b5 d5f6 e7f6 d2d3 d8e7 g1f3 d7d5");
    let before = game.clone();
    assert_eq!(play(&mut game, "e5d6"), Err(-106));
    assert_eq!(game, before);
    // In particular, the captured d5 pawn was never removed from the live board.
    assert!(
        game.pieces()
            .any(|p| p.pos == [3, 4] && p.color == Color::Black)
    );
    play(&mut game, "f1e2").unwrap();
}

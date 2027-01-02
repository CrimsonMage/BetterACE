//! Synthetic inputs passed through official C# ChessLogic, see ../oracle/generate.py.
use bace_activities::chess::{ChessMatch, Outcome};

fn diagram(game: &ChessMatch) -> String {
    let mut board = [b'.'; 64];
    for piece in game.pieces() {
        let [x, y] = piece.pos;
        let symbol = b".PRNBQK"[piece.kind as usize];
        board[(x + y * 8) as usize] = if piece.color as i32 == 0 {
            symbol
        } else {
            symbol.to_ascii_lowercase()
        };
    }
    String::from_utf8(board.to_vec()).unwrap()
}

#[test]
fn compiled_ace_move_boards_simple_ai_and_rank_deltas() {
    let mut lines = include_str!("fixtures/chess.txt").lines();
    assert_eq!(
        lines.next(),
        Some("# ACEmulator/ACE 47edade3bd3f6044b676d4eb877c4965c7eda62b")
    );
    let mut game = ChessMatch::default();
    let mut count = [0; 3];
    for line in lines {
        let fields: Vec<_> = line.split_whitespace().collect();
        let number = |i: usize| fields[i].parse::<i32>().unwrap();
        match fields[0] {
            "start" => {
                game = ChessMatch::default();
                game.join(1).unwrap();
                if fields.get(1) == Some(&"ai") {
                    assert!(game.join_ai());
                } else {
                    game.join(2).unwrap();
                }
            }
            "move" | "ai" => {
                let old = game.clone();
                let from = [number(2), number(3)];
                let to = [number(4), number(5)];
                let actual = if fields[0] == "ai" {
                    count[1] += 1;
                    let turn = game.ai_move().unwrap();
                    assert_eq!((turn.from, turn.piece.pos), (from, to), "{line}");
                    turn.result
                } else {
                    count[0] += 1;
                    match game.play(number(1) as u32 + 1, from, to) {
                        Ok(turn) => turn.result,
                        Err(code) => {
                            assert_eq!(game, old);
                            code
                        }
                    }
                };
                assert_eq!(actual, number(6), "{line}");
                assert_eq!(diagram(&game), fields[7], "{line}");
            }
            "ranks" => {
                count[2] += 1;
                let winner = if number(3) == 0 {
                    Outcome::White
                } else {
                    Outcome::Black
                };
                assert_eq!(
                    winner.ranks(number(1), number(2)),
                    [number(4), number(5)],
                    "{line}"
                );
            }
            _ => panic!("unexpected fixture row {line}"),
        }
    }
    assert_eq!(count, [77, 20, 14]);
}

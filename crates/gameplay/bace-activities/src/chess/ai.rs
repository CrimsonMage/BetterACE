//! Pinned ACE's ChessLogic.AsyncCalculateAiSimpleMove with isolated position trials.

use super::{Color, Kind, Turn, board::Board};

impl Board {
    pub(super) fn ai_move(&self) -> Option<(Self, Turn)> {
        // ACE starts the score at zero and falls back to the first legal move.
        let mut best = None;
        let mut high = 0;
        self.legal_moves(|next, turn| {
            if next.in_check(next.turn) && !next.has_move() {
                best = Some((next, turn));
                return true;
            }
            let score = next.score();
            if best.is_none() || score > high {
                best = Some((next, turn));
                high = high.max(score);
            }
            false
        });
        best
    }

    fn score(&self) -> i32 {
        self.pieces()
            .map(|piece| {
                let [file, rank] = piece.pos;
                let black = piece.color == Color::Black;
                let rank = if black && !matches!(piece.kind, Kind::Knight | Kind::Queen) {
                    7 - rank
                } else {
                    rank
                };
                let kind = piece.kind as usize - 1;
                let value = WORTH[kind] + i32::from(BONUS[kind][rank as usize][file as usize]);
                if black { value } else { -value }
            })
            .sum()
    }
}

// ACE.Server/Entity/Chess/Chess.cs PieceWorth and PieceSquareTable (credited
// there to the Chess Programming Wiki). All entries are exact half points.
// Knight and queen share the same table across colors; other ranks reverse.
const WORTH: [i32; 6] = [20, 100, 60, 60, 180, 1800];
const BONUS: [[[i8; 8]; 8]; 6] = [
    // Pawn
    [
        [0, 0, 0, 0, 0, 0, 0, 0],
        [10, 10, 10, 10, 10, 10, 10, 10],
        [2, 2, 4, 6, 6, 4, 2, 2],
        [1, 1, 2, 5, 5, 2, 1, 1],
        [0, 0, 0, 4, 4, 0, 0, 0],
        [1, -1, -2, 0, 0, -2, -1, 1],
        [1, 2, 2, -4, -4, 2, 2, 1],
        [0, 0, 0, 0, 0, 0, 0, 0],
    ],
    // Rook
    [
        [0, 0, 0, 0, 0, 0, 0, 0],
        [1, 2, 2, 2, 2, 2, 2, 1],
        [-1, 0, 0, 0, 0, 0, 0, -1],
        [-1, 0, 0, 0, 0, 0, 0, -1],
        [-1, 0, 0, 0, 0, 0, 0, -1],
        [-1, 0, 0, 0, 0, 0, 0, -1],
        [-1, 0, 0, 0, 0, 0, 0, -1],
        [0, 0, 0, 1, 1, 0, 0, 0],
    ],
    // Knight
    [
        [-10, -8, -6, -6, -6, -6, -8, -10],
        [-8, -4, 0, 0, 0, 0, -4, -8],
        [-6, 0, 2, 3, 3, 2, 0, -6],
        [-6, 1, 3, 4, 4, 3, 1, -6],
        [-6, 0, 3, 4, 4, 3, 0, -6],
        [-6, 1, 2, 3, 3, 2, 1, -6],
        [-8, -4, 0, 1, 1, 0, -4, -8],
        [-10, -8, -6, -6, -6, -6, -8, -10],
    ],
    // Bishop
    [
        [-4, -2, -2, -2, -2, -2, -2, -4],
        [-2, 0, 0, 0, 0, 0, 0, -2],
        [-2, 0, 1, 2, 2, 1, 0, -2],
        [-2, 1, 1, 2, 2, 1, 1, -2],
        [-2, 0, 2, 2, 2, 2, 0, -2],
        [-2, 2, 2, 2, 2, 2, 2, -2],
        [-2, 1, 0, 0, 0, 0, 1, -2],
        [-4, -2, -2, -2, -2, -2, -2, -4],
    ],
    // Queen
    [
        [-4, -2, -2, -1, -1, -2, -2, -4],
        [-2, 0, 0, 0, 0, 0, 0, -2],
        [-2, 0, 1, 1, 1, 1, 0, -2],
        [-1, 0, 1, 1, 1, 1, 0, -1],
        [0, 0, 1, 1, 1, 1, 0, -1],
        [-2, 1, 1, 1, 1, 1, 0, -2],
        [-2, 0, 1, 0, 0, 0, 0, -2],
        [-4, -2, -2, -1, -1, -2, -2, -4],
    ],
    // King
    [
        [-6, -8, -8, -10, -10, -8, -8, -6],
        [-6, -8, -8, -10, -10, -8, -8, -6],
        [-6, -8, -8, -10, -10, -8, -8, -6],
        [-6, -8, -8, -10, -10, -8, -8, -6],
        [-4, -6, -6, -8, -8, -6, -6, -4],
        [-2, -4, -4, -4, -4, -4, -4, -2],
        [4, 4, 0, 0, 0, 0, 4, 4],
        [4, 6, 2, 0, 0, 2, 6, 4],
    ],
];

//! Legal move generation in pinned ChessLogic traversal order, with king safety checks.

use super::{Color, Kind, Piece, Turn};
use Kind::{Bishop, King, Knight, Pawn, Queen, Rook};

type Pos = [i32; 2];
const KNIGHT: [Pos; 8] = [
    [1, 2],
    [2, 1],
    [2, -1],
    [1, -2],
    [-1, -2],
    [-2, -1],
    [-2, 1],
    [-1, 2],
];
const RAYS: [Pos; 8] = [
    [0, 1],
    [1, 1],
    [1, 0],
    [1, -1],
    [0, -1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
const ROOK: [Pos; 4] = [RAYS[0], RAYS[2], RAYS[4], RAYS[6]];
const BISHOP: [Pos; 4] = [RAYS[1], RAYS[3], RAYS[5], RAYS[7]];

fn valid([x, y]: Pos) -> bool {
    (0..8).contains(&x) && (0..8).contains(&y)
}

fn index([x, y]: Pos) -> usize {
    (x + y * 8) as usize
}

fn offset([x, y]: Pos, [dx, dy]: Pos) -> Pos {
    [x + dx, y + dy]
}

fn forward(color: Color) -> i32 {
    if color == Color::White { 1 } else { -1 }
}

// Only the kind and slot need to be copied when trying a candidate move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Occupant {
    kind: Kind,
    id: u8,
}

impl Occupant {
    fn at(self, pos: Pos) -> Piece {
        Piece {
            id: self.id,
            kind: self.kind,
            pos,
            color: if self.id < 16 {
                Color::White
            } else {
                Color::Black
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Board {
    squares: [Option<Occupant>; 64],
    kings: [Pos; 2],
    // Bit 0 permits castling with the a rook, bit 1 with the h rook.
    castles: [u8; 2],
    en_passant: Option<Pos>,
    pub(super) turn: Color,
}

impl Default for Board {
    fn default() -> Self {
        let mut board = Self {
            squares: [None; 64],
            kings: [[4, 0], [4, 7]],
            castles: [3, 3],
            en_passant: None,
            turn: Color::White,
        };
        for side in [Color::White, Color::Black] {
            let rank = board.kings[side as usize][1];
            let back = [Rook, Knight, Bishop, Queen, King, Bishop, Knight, Rook];
            for (x, kind) in back.into_iter().enumerate() {
                let id = side as u8 * 16 + x as u8;
                board.squares[index([x as i32, rank])] = Some(Occupant { kind, id });
                board.squares[index([x as i32, rank + forward(side)])] = Some(Occupant {
                    kind: Pawn,
                    id: id + 8,
                });
            }
        }
        board
    }
}

impl Board {
    pub(super) fn pieces(self) -> impl Iterator<Item = Piece> {
        self.squares
            .into_iter()
            .enumerate()
            .filter_map(|(i, piece)| {
                piece.map(|occupant| occupant.at([(i % 8) as i32, (i / 8) as i32]))
            })
    }

    fn piece(&self, pos: Pos) -> Option<Piece> {
        if !valid(pos) {
            return None;
        }
        self.squares[index(pos)].map(|occupant| occupant.at(pos))
    }

    pub(super) fn try_move(&self, side: Color, from: Pos, to: Pos) -> Result<(Self, Turn), i32> {
        if !valid(from) || !valid(to) {
            return Err(-104);
        }
        if self.turn != side {
            return Err(-3);
        }
        let piece = self.piece(from).ok_or(-102)?;
        if piece.color != side {
            return Err(-103);
        }
        if !self.destinations(piece, |target| target == to) {
            return Err(-1);
        }
        self.try_candidate(piece, to).ok_or(-106)
    }

    pub(super) fn in_check(&self, side: Color) -> bool {
        self.attacked(self.kings[side as usize], side.opponent())
    }

    // Trace from the victim. The same query works on empty transit squares during castling.
    fn attacked(&self, pos: Pos, by: Color) -> bool {
        for step in KNIGHT {
            if self
                .piece(offset(pos, step))
                .is_some_and(|p| p.color == by && p.kind == Knight)
            {
                return true;
            }
        }
        for step in RAYS {
            let mut square = offset(pos, step);
            let diagonal = step[0] != 0 && step[1] != 0;
            while valid(square) {
                if let Some(p) = self.piece(square) {
                    let adjacent = square == offset(pos, step);
                    if p.color == by
                        && match p.kind {
                            Rook => !diagonal,
                            Bishop => diagonal,
                            Queen => true,
                            King => adjacent,
                            Pawn => adjacent && diagonal && step[1] == -forward(by),
                            Knight => false,
                        }
                    {
                        return true;
                    }
                    break;
                }
                square = offset(square, step);
            }
        }
        false
    }

    /// A true callback result stops traversal. No history, heap or generated move list.
    pub(super) fn legal_moves(&self, mut visit: impl FnMut(Self, Turn) -> bool) -> bool {
        for piece in self.pieces().filter(|p| p.color == self.turn) {
            if self.destinations(piece, |to| {
                self.try_candidate(piece, to)
                    .is_some_and(|(next, turn)| visit(next, turn))
            }) {
                return true;
            }
        }
        false
    }

    pub(super) fn has_move(&self) -> bool {
        self.legal_moves(|_, _| true)
    }

    /// Geometric candidates only. The result must also leave the moving king safe.
    fn destinations(&self, piece: Piece, mut visit: impl FnMut(Pos) -> bool) -> bool {
        let steps: &[Pos] = match piece.kind {
            Knight => &KNIGHT,
            King | Queen => &RAYS,
            Bishop => &BISHOP,
            Rook => &ROOK,
            Pawn => return self.pawn_moves(piece, visit),
        };
        for &step in steps {
            let mut pos = offset(piece.pos, step);
            while valid(pos) {
                let target = self.piece(pos);
                if target.is_some_and(|other| other.color == piece.color || other.kind == King) {
                    break;
                }
                if visit(pos) {
                    return true;
                }
                if target.is_some() || matches!(piece.kind, Knight | King) {
                    break;
                }
                pos = offset(pos, step);
            }
        }
        if piece.kind == King {
            for direction in [1, -1] {
                if self.can_castle(piece, direction) && visit(offset(piece.pos, [2 * direction, 0]))
                {
                    return true;
                }
            }
        }
        false
    }

    fn pawn_moves(&self, pawn: Piece, mut visit: impl FnMut(Pos) -> bool) -> bool {
        let step = forward(pawn.color);
        let one = offset(pawn.pos, [0, step]);
        if valid(one) && self.piece(one).is_none() {
            if visit(one) {
                return true;
            }
            let two = offset(one, [0, step]);
            let start = if pawn.color == Color::White { 1 } else { 6 };
            if pawn.pos[1] == start && self.piece(two).is_none() && visit(two) {
                return true;
            }
        }
        for dx in [step, -step] {
            let to = offset(pawn.pos, [dx, step]);
            let capture = self
                .piece(to)
                .is_some_and(|other| other.color != pawn.color && other.kind != King);
            if (capture || self.en_passant == Some(to)) && visit(to) {
                return true;
            }
        }
        false
    }

    fn can_castle(&self, king: Piece, direction: i32) -> bool {
        let (bit, rook_file) = if direction > 0 { (2, 7) } else { (1, 0) };
        let rank = king.pos[1];
        if self.castles[king.color as usize] & bit == 0
            || !self
                .piece([rook_file, rank])
                .is_some_and(|p| p.color == king.color && p.kind == Rook)
            || self.in_check(king.color)
        {
            return false;
        }
        let mut file = king.pos[0] + direction;
        while file != rook_file {
            if self.piece([file, rank]).is_some() {
                return false;
            }
            file += direction;
        }
        // Check the crossing square with the king off its origin. The final square
        // is checked with both pieces relocated by try_candidate.
        let mut crossing = *self;
        crossing.squares[index(king.pos)] = None;
        !crossing.attacked(offset(king.pos, [direction, 0]), king.color.opponent())
    }

    fn revoke_rook(&mut self, piece: Piece) {
        if piece.kind == Rook {
            let bit = match piece.id % 16 {
                0 => 1,
                7 => 2,
                _ => return,
            };
            self.castles[piece.color as usize] &= !bit;
        }
    }

    /// Apply only a generated candidate. Both kings and all changed squares are
    /// validated on this copy before committing anything to the live match.
    fn try_candidate(&self, mut piece: Piece, to: Pos) -> Option<(Self, Turn)> {
        let mut next = *self;
        let from = piece.pos;
        let side = piece.color as usize;
        let victim = if piece.kind == Pawn && self.en_passant == Some(to) {
            [to[0], from[1]]
        } else {
            to
        };
        let captured = self.piece(victim);
        let mut result = if captured.is_some() { 2 } else { 1 };
        if let Some(old) = captured {
            next.squares[index(victim)] = None;
            next.revoke_rook(old);
        }

        let mut rook = None;
        next.en_passant = None;
        match piece.kind {
            King => {
                next.kings[side] = to;
                next.castles[side] = 0;
                if (from[0] - to[0]).abs() == 2 {
                    let start = [if to[0] == 6 { 7 } else { 0 }, from[1]];
                    let end = [(from[0] + to[0]) / 2, from[1]];
                    let moved = next.squares[index(start)].take()?;
                    next.squares[index(end)] = Some(moved);
                    rook = Some(moved.at(end));
                }
            }
            Rook => next.revoke_rook(piece),
            Pawn if to[1] == 0 || to[1] == 7 => {
                piece.kind = Queen;
                result |= 0x1000;
            }
            Pawn if (from[1] - to[1]).abs() == 2 => {
                next.en_passant = Some([from[0], (from[1] + to[1]) / 2]);
            }
            _ => {}
        }
        next.squares[index(from)] = None;
        piece.pos = to;
        next.squares[index(to)] = Some(Occupant {
            kind: piece.kind,
            id: piece.id,
        });
        if next.in_check(piece.color) {
            return None;
        }
        next.turn = self.turn.opponent();
        Some((
            next,
            Turn {
                piece,
                from,
                result,
                captured,
                rook,
            },
        ))
    }
}

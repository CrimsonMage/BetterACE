//! Bounded chess match state. Board motion and session ownership belong to simulation.
//! Based on ACE's ChessMatch, ChessLogic and Chess (ported from Anahera), see docs/chess.md.

mod ai;
mod board;

use board::Board;

/// Distance in meters to use a board and the separate ACE match leash.
pub const USE_RADIUS: f32 = 6.5;
pub const LEASH_RADIUS: f32 = 40.0;
pub const RANGE_CHECK_SECONDS: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Color {
    White = 0,
    Black = 1,
}

impl Color {
    pub const fn opponent(self) -> Self {
        match self {
            Self::White => Self::Black,
            Self::Black => Self::White,
        }
    }

    const fn win(self) -> Outcome {
        match self {
            Self::White => Outcome::White,
            Self::Black => Outcome::Black,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Outcome {
    Aborted = -2,
    Draw = -1,
    White = 0,
    Black = 1,
}

impl Outcome {
    /// ChessMatch.AdjustPlayerRanks. Call with 1400 for missing or AI ranks.
    pub fn ranks(self, white: i32, black: i32) -> [i32; 2] {
        let win = match self {
            Self::White => 1.0,
            Self::Black => 0.0,
            Self::Aborted | Self::Draw => return [white, black],
        };
        let difference = (i64::from(black) - i64::from(white)) as f32;
        let chance = 1.0 / (1.0 + 10_f64.powf(f64::from(difference / 400.0)));
        let delta = (50.0 * (win - chance)).round_ties_even() as i32;
        [white.saturating_add(delta), black.saturating_sub(delta)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Pawn = 1,
    Rook,
    Knight,
    Bishop,
    Queen,
    King,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Stable match-local slot, 0..16 white and 16..32 black. Never a world GUID.
    pub id: u8,
    pub pos: [i32; 2],
    pub kind: Kind,
    pub color: Color,
}

impl Piece {
    /// Patches v0.9.295, weenie type GamePiece (61), in ChessPieceType order.
    pub const fn wcid(self) -> u32 {
        let first = match self.color {
            Color::White => 14342,
            Color::Black => 14404,
        };
        first + self.kind as u32 - 1
    }

    pub const fn template(self) -> &'static str {
        let names = match self.color {
            Color::White => [
                "drudgepawn",
                "drudgerook",
                "drudgeknight",
                "drudgebishop",
                "drudgequeen",
                "drudgeking",
            ],
            Color::Black => [
                "mosswartpawn",
                "mosswartrook",
                "mosswartknight",
                "mosswartbishop",
                "mosswartqueen",
                "mosswartking",
            ],
        };
        names[self.kind as usize - 1]
    }
}

/// All starting pieces, regardless of which seats have been filled.
pub fn initial_pieces() -> impl Iterator<Item = Piece> {
    Board::default().pieces()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// Moving piece at its destination after any automatic promotion.
    pub piece: Piece,
    pub from: [i32; 2],
    /// ACE ChessMoveResult flags.
    pub result: i32,
    /// Captured piece at its original square, including en passant.
    pub captured: Option<Piece>,
    /// Castling rook at its destination.
    pub rook: Option<Piece>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChessMatch {
    board: Board,
    seats: [Option<u32>; 2],
    offers: [bool; 2],
    outcome: Option<Outcome>,
}

impl ChessMatch {
    pub fn join(&mut self, player: u32) -> Option<Color> {
        if player == 0 || self.outcome.is_some() || self.color(player).is_some() {
            return None;
        }
        let seat = [Color::White, Color::Black]
            .into_iter()
            .find(|&side| self.player(side).is_none())?;
        self.seats[seat as usize] = Some(player);
        Some(seat)
    }

    /// ACE's optional computer opponent always joins an existing human as black.
    pub fn join_ai(&mut self) -> bool {
        if self.outcome.is_some() || self.seats[0].is_none() || self.seats[1].is_some() {
            return false;
        }
        self.seats[1] = Some(0);
        true
    }

    /// AI uses GUID zero. Seats remain addressable for end-of-game reporting.
    pub fn player(&self, color: Color) -> Option<u32> {
        self.seats[color as usize]
    }

    pub fn color(&self, player: u32) -> Option<Color> {
        [Color::White, Color::Black]
            .into_iter()
            .find(|&side| self.player(side) == Some(player))
    }

    pub fn started(&self) -> bool {
        self.outcome.is_none() && self.seats[1].is_some()
    }

    pub fn turn(&self) -> Color {
        self.board.turn
    }

    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome
    }

    /// Joined sides only. The final position is retained for world cleanup.
    pub fn pieces(&self) -> impl Iterator<Item = Piece> {
        self.board
            .pieces()
            .filter(|p| self.player(p.color).is_some())
    }

    /// Return an ACE ChessMoveResult error on rejection without touching any state.
    pub fn play(&mut self, player: u32, from: [i32; 2], to: [i32; 2]) -> Result<Turn, i32> {
        if player == 0 || !self.started() {
            return Err(-2);
        }
        let side = self.color(player).ok_or(-2)?;
        let (next, change) = self.board.try_move(side, from, to)?;
        Ok(self.finish_turn(next, change))
    }

    pub fn ai_move(&mut self) -> Option<Turn> {
        if !self.started() || self.player(self.turn()) != Some(0) {
            return None;
        }
        let (next, change) = self.board.ai_move()?;
        Some(self.finish_turn(next, change))
    }

    fn finish_turn(&mut self, next: Board, mut change: Turn) -> Turn {
        let check = next.in_check(next.turn);
        if check {
            change.result |= 0x0400;
        }
        if !next.has_move() {
            self.outcome = Some(if check {
                change.result |= 0x0800;
                self.turn().win()
            } else {
                Outcome::Draw
            });
        }
        self.board = next;
        change
    }

    pub fn quit(&mut self, player: u32) -> Option<Outcome> {
        if player == 0 || self.outcome.is_some() {
            return None;
        }
        let side = self.color(player)?;
        self.outcome = Some(if self.started() {
            side.opponent().win()
        } else {
            Outcome::Aborted
        });
        self.outcome
    }

    /// Returns true for an accepted offer or retraction. Inspect outcome for agreement.
    pub fn stalemate(&mut self, player: u32, offer: bool) -> bool {
        let Some(side) = self.color(player) else {
            return false;
        };
        if player == 0 || !self.started() {
            return false;
        }
        self.offers[side as usize] = offer;
        if self.offers == [true, true] {
            self.outcome = Some(Outcome::Draw);
        }
        true
    }
}

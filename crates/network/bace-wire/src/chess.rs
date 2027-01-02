//! ACE 47edade3 GameActionChess*, GameEvent{JoinGameResponse,StartGame,
//! MoveResponse,OpponentTurn,OpponentStalemate,GameOver} and ChessMoveData.
use crate::{
    Reader, WireError,
    opcode::{GameActionType as A, GameEventType as E, GameMessageOpcode},
};

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum ChessAction {
    Join(u32),
    Quit,
    Move { from: [i32; 2], to: [i32; 2] },
    Pass,
    Stalemate(bool),
}

impl ChessAction {
    pub fn decode(action: A, payload: &[u8]) -> Result<Self, WireError> {
        let mut r = Reader::new(payload);
        let request = match action {
            A::ChessJoin => {
                let board = r.u32()?;
                let _unused_color = r.u32()?;
                Self::Join(board)
            }
            A::ChessQuit => Self::Quit,
            A::ChessMove => {
                let mut square = || {
                    let xy = [r.u32()?, r.u32()?];
                    if xy.iter().any(|&v| v >= 8) {
                        return Err(WireError::InvalidEncoding);
                    }
                    Ok(xy.map(|v| v as i32))
                };
                Self::Move {
                    from: square()?,
                    to: square()?,
                }
            }
            A::ChessMovePass => Self::Pass,
            A::ChessStalemate => Self::Stalemate(r.u32()? != 0),
            _ => return Err(WireError::UnexpectedOpcode(action.0)),
        };
        if r.remaining() != 0 {
            return Err(WireError::InvalidLength);
        }
        Ok(request)
    }
}

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub struct ChessEvent {
    pub board: u32,
    pub message: ChessMessage,
}
#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum ChessMessage {
    Joined(i32),
    Start(i32),
    MoveResult(i32),
    OpponentTurn {
        color: i32,
        player: u32,
        from: [i32; 2],
        to: [i32; 2],
    },
    Stalemate {
        color: i32,
        offered: bool,
    },
    Over(i32),
}
impl ChessEvent {
    pub fn encode(self, actor: u32, sequence: u32) -> Vec<u8> {
        use ChessMessage::*;
        let (op, value) = match self.message {
            Joined(c) => (E::JoinGameResponse, c),
            Start(c) => (E::StartGame, c),
            MoveResult(r) => (E::MoveResponse, r),
            OpponentTurn { color, .. } => (E::OpponentTurn, color),
            Stalemate { color, .. } => (E::OpponentStalemate, color),
            Over(r) => (E::GameOver, r),
        };
        let mut w = crate::envelope::message_writer(GameMessageOpcode::GameEvent);
        for word in [actor, sequence, op.0, self.board, value as u32] {
            w.u32(word);
        }
        match self.message {
            OpponentTurn {
                player, from, to, ..
            } => {
                // FromTo is type 5. The official writer omits PieceGuid.
                w.u32(5);
                w.u32(player);
                for axis in from.into_iter().chain(to) {
                    w.u32(axis as u32);
                }
            }
            Stalemate { offered, .. } => w.u32(u32::from(offered)),
            _ => {}
        }
        w.into_bytes()
    }
}

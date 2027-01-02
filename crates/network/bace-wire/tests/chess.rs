//! Independent ACE 47edade3 layout vectors from GameActionChess* and the
//! six GameEvent wrappers. Coordinates are signed X,Y DWORD pairs.
use bace_wire::{
    chess::{ChessAction as C, ChessEvent, ChessMessage::*},
    opcode::GameActionType as A,
};
fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[test]
fn ace_actions_and_strict_payload_boundaries() {
    for (op, words, expected) in [
        (0x269, vec![123, u32::MAX], C::Join(123)),
        (0x26a, vec![], C::Quit),
        (
            0x26b,
            vec![4, 1, 4, 3],
            C::Move {
                from: [4, 1],
                to: [4, 3],
            },
        ),
        (0x26d, vec![], C::Pass),
        (0x26e, vec![u32::MAX], C::Stalemate(true)),
        (0x26e, vec![0], C::Stalemate(false)),
    ] {
        let mut payload = bytes(&words);
        assert_eq!(C::decode(A(op), &payload), Ok(expected));
        for n in 0..payload.len() {
            assert!(C::decode(A(op), &payload[..n]).is_err());
        }
        payload.push(0);
        assert!(C::decode(A(op), &payload).is_err());
    }
    for bad in [8, u32::MAX, 0x80000000] {
        for i in 0..4 {
            let mut words = [0; 4];
            words[i] = bad;
            assert!(C::decode(A(0x26b), &bytes(&words)).is_err());
        }
    }
}
#[test]
fn ace_game_event_dwords() {
    for (message, body) in [
        (Joined(-1), vec![0x281, 32, u32::MAX]),
        (Start(0), vec![0x282, 32, 0]),
        (MoveResult(-3), vec![0x283, 32, 0xfffffffd]),
        (
            OpponentTurn {
                color: 1,
                player: 17,
                from: [4, 6],
                to: [4, 4],
            },
            vec![0x284, 32, 1, 5, 17, 4, 6, 4, 4],
        ),
        (
            Stalemate {
                color: 0,
                offered: true,
            },
            vec![0x285, 32, 0, 1],
        ),
        (Over(-2), vec![0x28c, 32, 0xfffffffe]),
    ] {
        assert_eq!(
            ChessEvent { board: 32, message }.encode(16, 7),
            [bytes(&[0xf7b0, 16, 7]), bytes(&body)].concat()
        );
    }
}

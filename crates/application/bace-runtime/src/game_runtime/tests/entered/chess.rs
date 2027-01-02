//! Pinned ACE Game.ActOnJoin, ChessMatch.FinishTurn and ChessMatch.Finish.
//! Both accounts enter through UDP on the accepted Holtburg board's landblock.
use super::*;
use bace_wire::opcode::{GameActionType as A, GameEventType as E, GameMessageOpcode as M};
use std::collections::BTreeMap;

// Patches v0.9.295, WCID 14341 at (135.97, 133.313, 94.45).
const BOARD: u32 = 0x7a9b_2001;
fn beside_board(y: f32) -> bace_content::Position {
    bace_content::Position {
        obj_cell_id: 0xa9b2_002e,
        // Offset east of the two DAT seats centered at x=135.97.
        position_x: 139.4,
        position_y: y,
        position_z: 94.005,
        rotation_w: 1.,
        ..Default::default()
    }
}

fn action(sequence: u32, action: A, fields: &[u32]) -> Vec<u8> {
    let payload: Vec<_> = fields.iter().flat_map(|v| v.to_le_bytes()).collect();
    bace_wire::GameActionEnvelope {
        sequence,
        action,
        payload: &payload,
    }
    .encode(1024)
    .unwrap()
}

fn received(peer: &client::Client, start: usize, actor: EntityId, kind: E, fields: &[u32]) -> bool {
    for message in &peer.messages[start..] {
        let Ok(event) = bace_wire::GameEventEnvelope::decode(&message.bytes, 1024) else {
            continue;
        };
        if event.event == kind {
            assert_eq!(message.queue, 9);
            assert_eq!(event.object_id, actor.0);
            let expected: Vec<_> = fields.iter().flat_map(|v| v.to_le_bytes()).collect();
            assert_eq!(event.payload, expected, "{kind:?}");
            return true;
        }
    }
    false
}

fn pieces(runtime: &GameRuntime, peer: &client::Client, start: usize) -> BTreeMap<u32, u32> {
    peer.messages[start..]
        .iter()
        .filter_map(|m| {
            if m.queue != 10 || !m.bytes.starts_with(&M::ObjectCreate.0.to_le_bytes()) {
                return None;
            }
            let id = u32::from_le_bytes(m.bytes.get(4..8)?.try_into().ok()?);
            let description = runtime
                .visibility
                .service
                .registered_object_description(EntityId(id))?;
            let wcid = description.game.class_id;
            matches!(wcid,14342..=14347 | 14404..=14409).then_some((id, wcid))
        })
        .collect()
}

async fn wait(
    stage: &str,
    f: &mut EnteredFixture,
    second: &mut client::Client,
    ready: impl Fn(&GameRuntime, &client::Client, &client::Client) -> bool,
) {
    eprintln!("chess waiting for {stage}");
    tokio::time::timeout(
        Duration::from_secs(25),
        poll_until_pair(&mut f.runtime, &mut f.client, second, ready),
    )
    .await
    .unwrap_or_else(|_| panic!("chess timed out waiting for {stage}"));
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn two_players_play_chess_at_holtburg_and_save_scores() {
    let mut f = Box::pin(fixture_with_early_action(
        vec![],
        0,
        false,
        false,
        false,
        None,
        Some(beside_board(128.0)),
    ))
    .await;
    let (mut second, key, black, _, _) = Box::pin(inventory::enter_second_player_at(
        &mut f,
        false,
        Some(beside_board(138.5)),
    ))
    .await;
    let white = f.binding.actor;
    let first = f.key;
    let ready = action(1, A::LoginComplete, &[]);
    f.client.send_message_on_queue(&f.runtime, first, 3, &ready);
    second.send_message_on_queue(&f.runtime, key, 3, &ready);
    wait(
        "both players and the board",
        &mut f,
        &mut second,
        |r, w, b| {
            [white, black].iter().all(|&p| {
                r.visibility
                    .service
                    .test_accepted_view(p)
                    .is_some_and(|v| v.grounded && !v.held)
            }) && w.has_create(BOARD, 0)
                && b.has_create(BOARD, 0)
                && [first, key]
                    .iter()
                    .all(|&k| r.visibility.service.knows(k, EntityId(BOARD)))
        },
    )
    .await;

    let ws = f.client.messages.len();
    let bs = second.messages.len();
    f.client
        .send_message_on_queue(&f.runtime, first, 3, &action(2, A::Use, &[BOARD]));
    wait(
        "white admission and drudges",
        &mut f,
        &mut second,
        |r, w, b| {
            received(w, ws, white, E::JoinGameResponse, &[BOARD, 0])
                && received(w, ws, white, E::UseDone, &[0])
                && pieces(r, w, ws).len() == 16
                && pieces(r, b, bs).len() == 16
        },
    )
    .await;

    // An untrusted request for white cannot dislodge the seated player.
    second.send_message_on_queue(&f.runtime, key, 3, &action(2, A::ChessJoin, &[BOARD, 0]));
    wait(
        "black admission, start and 32 piece creates",
        &mut f,
        &mut second,
        |r, w, b| {
            received(b, bs, black, E::JoinGameResponse, &[BOARD, 1])
                && received(w, ws, white, E::StartGame, &[BOARD, 0])
                && received(b, bs, black, E::StartGame, &[BOARD, 0])
                && pieces(r, w, ws).len() == 32
                && pieces(r, b, bs).len() == 32
        },
    )
    .await;
    let ids = pieces(&f.runtime, &f.client, ws);
    assert_eq!(ids, pieces(&f.runtime, &second, bs));
    for side in [14342, 14404] {
        for (kind, count) in [8, 2, 2, 2, 1, 1].into_iter().enumerate() {
            assert_eq!(
                ids.values()
                    .filter(|&&class| class == side + kind as u32)
                    .count(),
                count
            );
        }
    }

    // Out-of-bounds and truncated actions must leave the session usable
    // and may not change the board or consume White's turn.
    f.client.send_message_on_queue(
        &f.runtime,
        first,
        3,
        &action(3, A::ChessMove, &[4, 1, 8, 2]),
    );
    f.client
        .send_message_on_queue(&f.runtime, first, 3, &action(4, A::ChessMove, &[4, 1]));
    // Pass is a no-op in ACE. The empty square is rejected, then White still moves.
    f.client
        .send_message_on_queue(&f.runtime, first, 3, &action(5, A::ChessMovePass, &[]));
    f.client.send_message_on_queue(
        &f.runtime,
        first,
        3,
        &action(6, A::ChessMove, &[4, 2, 4, 3]),
    );
    wait("rejected empty square", &mut f, &mut second, |_, w, _| {
        received(w, ws, white, E::MoveResponse, &[BOARD, (-102i32) as u32])
    })
    .await;
    let ws = f.client.messages.len();
    f.client.send_message_on_queue(
        &f.runtime,
        first,
        3,
        &action(7, A::ChessMove, &[4, 1, 4, 3]),
    );
    wait("e2-e4 and opponent turn", &mut f, &mut second, |_, w, b| {
        received(w, ws, white, E::MoveResponse, &[BOARD, 1])
            && received(
                b,
                bs,
                black,
                E::OpponentTurn,
                &[BOARD, 0, 5, white.0, 4, 1, 4, 3],
            )
    })
    .await;
    for offer in [1, 0] {
        let start = f.client.messages.len();
        second.send_message_on_queue(
            &f.runtime,
            key,
            3,
            &action(4 - offer, A::ChessStalemate, &[offer]),
        );
        wait(
            "draw offer or retraction",
            &mut f,
            &mut second,
            |_, w, _| received(w, start, white, E::OpponentStalemate, &[BOARD, 1, offer]),
        )
        .await;
    }
    second.send_message_on_queue(&f.runtime, key, 3, &action(5, A::ChessQuit, &[]));
    wait(
        "resignation and piece retirement",
        &mut f,
        &mut second,
        |_, w, b| {
            received(w, ws, white, E::GameOver, &[BOARD, 0])
                && received(b, bs, black, E::GameOver, &[BOARD, 0])
                && ids
                    .keys()
                    .all(|&id| w.has_delete(id, ws) && b.has_delete(id, bs))
        },
    )
    .await;

    let logout = M::CharacterLogOff.0.to_le_bytes();
    f.client
        .send_message_on_queue(&f.runtime, first, 9, &logout);
    second.send_message_on_queue(&f.runtime, key, 9, &logout);
    wait("both durable logouts", &mut f, &mut second, |r, _, _| {
        [first, key]
            .iter()
            .all(|k| r.sessions.get(k).is_some_and(|s| s.loading.is_none()))
    })
    .await;
    for (player, expected) in [(white, [1425, 1, 1, 0]), (black, [1375, 1, 0, 1])] {
        let row = f
            .runtime
            .bootstrap
            .store
            .load(player.0)
            .await
            .unwrap()
            .unwrap();
        let save = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
        let score = [181, 182, 183, 184].map(|id| {
            save.player
                .entity
                .state
                .properties
                .ints
                .iter()
                .find(|p| p.id == id)
                .map_or(0, |p| p.value)
        });
        assert_eq!(score, expected, "saved chess score for {player:?}");
    }
    second.disconnect(&f.runtime, key);
    f.shutdown().await;
}

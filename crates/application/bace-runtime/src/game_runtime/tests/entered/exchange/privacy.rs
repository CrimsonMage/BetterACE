//! Server privacy regression using two authenticated loopback clients.
use super::*;

fn outdoor(cell: u32, x: f32, z: f32) -> bace_content::Position {
    bace_content::Position {
        obj_cell_id: cell,
        position_x: x,
        position_y: 60.,
        position_z: z + 0.005,
        rotation_w: 1.,
        ..Default::default()
    }
}

fn no_target_output(client: &client::Client, start: usize, other: EntityId) {
    assert!(event(client, start, E::RegisterTrade).is_none());
    assert!(!client.has_create(other.0, start));
    for message in &client.messages[start..] {
        if let Ok(update) = bace_wire::PositionUpdate::decode(&message.bytes) {
            assert_ne!(update.object_id, other.0, "remote position disclosure");
        }
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn distant_trade_requests_disclose_no_position_to_either_player() {
    // Two flat outdoor cells in the south and north, over 32 km apart.
    let a = outdoor(0xeb31_002b, 132., 98.);
    let b = outdoor(0x90c2_0023, 108., 92.);
    let cells = [a.obj_cell_id, b.obj_cell_id];
    let mut f = Box::pin(fixture_with_early_action(
        vec![],
        0,
        false,
        false,
        false,
        None,
        Some(a),
    ))
    .await;
    let (mut second, key, other, _, _) =
        Box::pin(inventory::enter_second_player_at(&mut f, false, Some(b))).await;
    let me = f.binding.actor;
    let ready = action(1, A::LoginComplete, &[]);
    f.client.send_message_on_queue(&f.runtime, f.key, 3, &ready);
    second.send_message_on_queue(&f.runtime, key, 3, &ready);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        [me, other].into_iter().zip(cells).all(|(id, cell)| {
            r.visibility
                .service
                .test_accepted_view(id)
                .is_some_and(|v| v.grounded && !v.held && v.cell == cell)
        })
    })
    .await;
    assert!(!f.runtime.visibility.service.knows(f.key, other));
    assert!(!f.runtime.visibility.service.knows(key, me));
    let first_start = f.client.messages.len();
    let second_start = second.messages.len();
    f.client.send_message_on_queue(
        &f.runtime,
        f.key,
        3,
        &action(2, A::OpenTradeNegotiations, &[other.0]),
    );
    second.send_message_on_queue(
        &f.runtime,
        key,
        3,
        &action(2, A::OpenTradeNegotiations, &[me.0]),
    );
    // Require both requests to reach the handler. Lost datagrams cannot pass.
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        r.denied_trade_opens() == 2
    })
    .await;
    // Keep polling both UDP sockets past the packet flush and simulation ticks.
    let drain = std::time::Instant::now();
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, _, _| {
        drain.elapsed() >= Duration::from_millis(500)
    })
    .await;
    no_target_output(&f.client, first_start, other);
    no_target_output(&second, second_start, me);
    second.disconnect(&f.runtime, key);
    f.shutdown().await;
}

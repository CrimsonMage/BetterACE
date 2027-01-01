//! Pinned ACE Player.HandleMRT. Verify the public property and the issuer's
//! Broadcast travel on the UI queue, including the second bool sequence.
use super::{entered_traveler, travel_packet};
use crate::game_runtime::tests::entered::poll_until;
use bace_wire::opcode::{GameActionType, GameMessageOpcode};

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn sentinel_mrt_toggles_public_property_and_private_broadcast_over_udp() {
    let mut world = Box::pin(entered_traveler(false)).await;
    let actor = world.binding.actor;
    let key = world.key;
    for (seq, enabled, expected) in [
        (2, true, "Bypass Housing Barriers now set to: True"),
        (3, false, "Bypass Housing Barriers now set to: False"),
    ] {
        let start = world.client.messages.len();
        let mut input = bace_wire::Writer::new();
        input.string16("@mrt").unwrap();
        world.client.send_message_on_queue(
            &world.runtime,
            key,
            3,
            &travel_packet(seq, GameActionType::Talk, &input.into_bytes()),
        );
        poll_until(&mut world.runtime, &mut world.client, |runtime, client| {
            assert_eq!(runtime.staff_failure(), None);
            let mut seen = false;
            for message in &client.messages[start..] {
                let mut r = bace_wire::Reader::new(&message.bytes);
                match r.u32() {
                    Ok(0x02d2) if message.bytes.get(9..13) == Some(&25u32.to_le_bytes()) => {
                        assert_eq!(message.queue, 9);
                        assert_eq!(r.take(1).unwrap(), &[(seq - 2) as u8]);
                        assert_eq!(r.u32(), Ok(actor.0));
                        assert_eq!(r.u32(), Ok(25));
                        assert_eq!(r.u32(), Ok(u32::from(enabled)));
                        assert!(!seen);
                        seen = true;
                    }
                    Ok(code)
                        if code == GameMessageOpcode::ServerMessage.0
                            && r.string16(4096).is_ok_and(|text| text == expected) =>
                    {
                        assert_eq!(message.queue, 9);
                        assert_eq!(r.u32(), Ok(0));
                        assert!(seen);
                        assert_eq!(
                            runtime
                                .visibility
                                .service
                                .ignores_house_barriers(actor, key.generation),
                            enabled
                        );
                        return !runtime.staff.has_pending();
                    }
                    _ => (),
                }
            }
            false
        })
        .await;
    }
    world.shutdown().await;
}

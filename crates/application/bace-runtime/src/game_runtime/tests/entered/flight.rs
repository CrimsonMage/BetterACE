//! Indexed retail da50a013 JumpPack::Pack and AutonomousPositionPack::Pack.
//! Use real UDP for both the launch and the forged follow-up contacts.
use super::*;
use bace_replication::SequenceKind as K;
use bace_wire::{GameActionEnvelope, WirePosition, Writer, opcode::GameActionType as A};

fn stamps(f: &mut EnteredFixture) -> [u16; 4] {
    let replica = f.runtime.players.replication(f.binding.actor).unwrap();
    [
        K::ObjectInstance,
        K::ObjectServerControl,
        K::ObjectTeleport,
        K::ObjectForcePosition,
    ]
    .map(|kind| replica.properties.current(kind, 0))
}

fn send(f: &mut EnteredFixture, sequence: u32, action: A, position: WirePosition) -> u16 {
    let epochs = stamps(f);
    let mut payload = Writer::new();
    if action == A::Jump {
        payload.f32(0.1); // Starter stamina only covers a short jump.
        for component in [500., -700., 2000.] {
            payload.f32(component);
        }
    }
    position.write(&mut payload);
    for epoch in epochs {
        payload.u16(epoch);
    }
    if action == A::AutonomousPosition {
        payload.bytes(&[1, 0, 0, 0]); // Claim a walkable contact in the sky.
    }
    let action = GameActionEnvelope {
        sequence,
        action,
        payload: &payload.into_bytes(),
    }
    .encode(128)
    .unwrap();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &action);
    epochs[3]
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn retail_udp_jump_and_false_contacts_never_install_reported_velocity_or_altitude() {
    let mut f = Box::pin(fixture()).await;
    let actor = f.binding.actor;
    poll_until(&mut f.runtime, &mut f.client, |runtime, _| {
        runtime
            .visibility
            .service
            .test_accepted_view(actor)
            .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let start = f
        .runtime
        .visibility
        .service
        .test_accepted_view(actor)
        .unwrap()
        .clone();
    let mut sky = WirePosition {
        cell: start.cell,
        origin: start.position,
        rotation: [1., 0., 0., 0.],
    };
    sky.origin[2] += 2000.;
    let mut previous = send(&mut f, 1, A::Jump, sky);
    let mut sequence = 1;
    let mut airborne = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(12);
    loop {
        f.runtime.poll_now().unwrap();
        f.client.drain(&f.runtime);
        let v = f
            .runtime
            .visibility
            .service
            .test_accepted_view(actor)
            .unwrap();
        assert_eq!(v.cell, start.cell);
        for i in 0..2 {
            assert!((v.position[i] - start.position[i]).abs() < 0.05, "{v:?}");
            assert!(v.velocity[i].abs() < 0.1, "{v:?}");
        }
        assert!(v.velocity[2].abs() < 21., "{v:?}");
        let rise = v.position[2] - start.position[2];
        assert!(rise < 2.25, "{v:?}");
        if !v.grounded {
            airborne = true;
        }
        let landed = airborne && v.grounded;
        let force = stamps(&mut f)[3];
        if force != previous {
            if sequence < 4 {
                sequence += 1;
                previous = send(&mut f, sequence, A::AutonomousPosition, sky);
            } else if landed {
                assert!(rise.abs() < 0.05, "landing height {rise}");
                break;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "observed flight {airborne}, request {sequence}, force {force}, previous {previous}"
        );
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    // Increase the last claimed height by 10 cm per packet. Each heading
    // change must reach the accepted visibility view, proving the server
    // processed the report rather than passing because it dropped the input.
    let floor = start.position;
    let force_before = stamps(&mut f)[3];
    for step in 1..=21 {
        let yaw = step as f32 * 0.1;
        let (sin, cos) = (yaw * 0.5).sin_cos();
        let report = WirePosition {
            cell: start.cell,
            origin: [floor[0], floor[1], floor[2] + step as f32 * 0.1],
            rotation: [cos, 0., 0., sin],
        };
        sequence += 1;
        send(&mut f, sequence, A::AutonomousPosition, report);
        tokio::time::timeout(
            Duration::from_secs(5),
            poll_until(&mut f.runtime, &mut f.client, |runtime, _| {
                let view = runtime
                    .visibility
                    .service
                    .test_accepted_view(actor)
                    .unwrap();
                assert!(view.grounded, "{view:?}");
                for (actual, expected) in view.position.iter().zip(floor) {
                    assert!((actual - expected).abs() < 0.01, "{view:?}");
                }
                (view.heading_radians - yaw).abs() < 0.001
            }),
        )
        .await
        .expect("accepted heading for each incremental report");
        if step <= 19 {
            assert_eq!(stamps(&mut f)[3], force_before);
        }
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        while stamps(&mut f)[3] == force_before {
            f.runtime.poll_now().unwrap();
            f.client.drain(&f.runtime);
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await
    .expect("off-floor prediction corrected cumulatively");
    f.shutdown().await;
}

use super::*;
use bace_gameplay_api::locomotion::*;
use locomotion::{admit_locomotion, command, state};

fn ticks(k: &mut Kernel, count: usize) {
    for _ in 0..count {
        k.step().unwrap();
    }
}
fn position(k: &Kernel, b: CharacterBinding) -> Vec3 {
    k.world().body(b.actor).unwrap().accepted().position()
}
fn send(k: &mut Kernel, b: CharacterBinding, seq: u32, request: LocomotionRequest, p: Vec3) {
    let mut c = command(b, seq, request);
    c.reported_stop = Some((0x100, [p.x, p.y, p.z]));
    let result = k.apply_locomotion(c);
    assert!(result.result.is_ok(), "{result:?}");
}
fn moving() -> (Kernel, CharacterBinding, Vec3) {
    let (k, input) = fixture();
    let (mut k, b) = admit_locomotion(k, input, 1.);
    ticks(&mut k, 2);
    let p = position(&k, b);
    send(&mut k, b, 1, LocomotionRequest::State(state()), p);
    ticks(&mut k, 14);
    let here = position(&k, b);
    assert!(here.y > p.y + 1.);
    (k, b, here)
}
fn release(k: &mut Kernel, b: CharacterBinding, p: Vec3) {
    let mut stop = state();
    stop.forward = (0x41000003, 0, 1.);
    send(k, b, 2, LocomotionRequest::State(stop), p);
    ticks(k, 1); // velocity becomes zero
}

#[test]
fn idle_stop_waits_three_seconds_then_corrects_both_stop_directions_once() {
    for drift in [-0.75, 0.5, 0.75] {
        let (mut k, b, here) = moving();
        let report = here + Vec3::new(0., drift, 0.);
        release(&mut k, b, report);
        ticks(&mut k, 89);
        assert_eq!(position(&k, b), here);
        ticks(&mut k, 1);
        let delta = position(&k, b) - here;
        assert!(
            delta.y * drift > 0. && delta.y.abs() < 0.3,
            "{delta:?} drift={drift}"
        );
        ticks(&mut k, 30);
        let corrected = position(&k, b);
        assert!(
            (corrected.y - report.y).abs() < 0.14,
            "{corrected:?} {report:?}"
        );
        assert_eq!(corrected.x, here.x);
        let state = k.world().body(b.actor).unwrap().accepted();
        assert!(state.grounded());
        assert_eq!(state.epoch(), 0);
        assert_eq!(state.velocity(), Vec3::ZERO);
        send(
            &mut k,
            b,
            3,
            LocomotionRequest::ObservePosition,
            corrected + Vec3::new(0., 0.75, 0.),
        );
        ticks(&mut k, 190);
        assert_eq!(position(&k, b), corrected);
    }
}

#[test]
fn idle_stop_does_not_trust_reports_without_recent_corresponding_motion() {
    for drift in [
        Vec3::new(0., 0.499, 0.),
        Vec3::new(1., 0., 0.),
        Vec3::new(0., 0.6, 0.8),
        Vec3::new(0., 7., 0.),
    ] {
        let (mut k, b, here) = moving();
        release(&mut k, b, here + drift);
        ticks(&mut k, 185);
        assert_eq!(position(&k, b), here, "{drift:?}");
    }
}

#[test]
fn idle_stop_replaces_observation_without_restarting_quiet_time() {
    let (mut k, b, here) = moving();
    release(&mut k, b, here);
    ticks(&mut k, 60);
    let report = here + Vec3::new(0., -0.7, 0.);
    send(&mut k, b, 3, LocomotionRequest::ObservePosition, report);
    ticks(&mut k, 29);
    assert_eq!(position(&k, b), here);
    ticks(&mut k, 1);
    assert!(position(&k, b).y < here.y);
    send(&mut k, b, 4, LocomotionRequest::State(state()), here);
    ticks(&mut k, 4);
    assert!(position(&k, b).y > here.y);
}

#[test]
fn idle_stop_cancels_on_jump_and_teleport() {
    for jump in [false, true] {
        let (mut k, b, here) = moving();
        release(&mut k, b, here + Vec3::new(0., -0.8, 0.));
        ticks(&mut k, 89);
        if jump {
            send(&mut k, b, 3, LocomotionRequest::Jump { extent: 0.5 }, here);
        } else {
            k.enqueue(Command::ServerTeleport {
                actor: b.actor,
                cell: CellId(0x100),
                position: here,
            })
            .unwrap();
        }
        ticks(&mut k, 200);
        assert!((position(&k, b).y - here.y).abs() < 0.001);
    }
}

#[test]
fn idle_stop_cannot_extend_a_legal_run_through_the_cell_boundary() {
    // The cell ends at y=20. A radius 0.5 player cannot reach the report.
    let (mut k, b, _) = moving();
    for _ in 0..120 {
        if position(&k, b).y > 18.9 {
            break;
        }
        ticks(&mut k, 1);
    }
    let here = position(&k, b);
    assert!(here.y > 18.9 && here.y < 19.5, "{here:?}");
    release(&mut k, b, here + Vec3::new(0., 1.2, 0.));
    ticks(&mut k, 185);
    let pos = position(&k, b);
    assert_eq!(pos, here, "a blocked stop must not even begin");
    assert!(k.world().body(b.actor).unwrap().accepted().grounded());
    ticks(&mut k, 185);
    assert_eq!(position(&k, b), pos);
}

#[test]
fn idle_stop_retires_a_pending_offset_when_a_new_report_matches() {
    let (mut k, b, here) = moving();
    release(&mut k, b, here + Vec3::new(0., 0.8, 0.));
    ticks(&mut k, 89);
    send(&mut k, b, 3, LocomotionRequest::ObservePosition, here);
    ticks(&mut k, 200);
    assert_eq!(position(&k, b), here);
}

#[test]
fn idle_stop_cannot_be_redirected_or_repeated_by_a_late_report() {
    let (mut k, b, here) = moving();
    release(&mut k, b, here + Vec3::new(0., 0.9, 0.));
    ticks(&mut k, 90);
    let started = position(&k, b);
    assert!(started.y > here.y);
    send(
        &mut k,
        b,
        3,
        LocomotionRequest::ObservePosition,
        here - Vec3::new(0., 0.8, 0.),
    );
    ticks(&mut k, 210);
    assert_eq!(position(&k, b), started);
}

#[test]
fn idle_stop_rejects_the_outer_limit_even_with_enough_run_history() {
    let (mut k, b, _) = moving();
    ticks(&mut k, 18);
    let here = position(&k, b);
    assert!(here.y > 5.);
    release(&mut k, b, here - Vec3::new(0., 5., 0.));
    ticks(&mut k, 180);
    assert_eq!(position(&k, b), here);
}

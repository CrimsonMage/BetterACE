//! Bounded per-peer retry ordering for game ingress.
use super::{NetworkEvent, SessionKey};

pub(super) fn event_bytes(event: &NetworkEvent) -> usize {
    match event {
        NetworkEvent::Message { message, .. } => message.bytes.len(),
        NetworkEvent::Login { request, .. } => {
            request.account.len()
                + request.client_version.len()
                + request.account_to_login_as.len()
                + match &request.credential {
                    bace_wire::LoginCredential::Password(p)
                    | bace_wire::LoginCredential::GlsTicket(p) => p.len(),
                    _ => 0,
                }
        }
        _ => 0,
    }
}

fn event_key(event: &NetworkEvent) -> SessionKey {
    match event {
        NetworkEvent::ReliableBatchAdmission { key, .. }
        | NetworkEvent::CommandRejected { key }
        | NetworkEvent::Connected { key }
        | NetworkEvent::Login { key, .. }
        | NetworkEvent::Message { key, .. }
        | NetworkEvent::Terminated { key, .. } => *key,
    }
}

pub(super) fn drive_retained_ingress(
    input: &mut std::collections::VecDeque<NetworkEvent>,
    work: usize,
    message_bytes: usize,
    mut handle: impl FnMut(NetworkEvent) -> Result<(), Box<NetworkEvent>>,
) -> usize {
    let mut blocked = std::collections::BTreeSet::new();
    let mut blocked_control = std::collections::BTreeSet::new();
    let mut delayed = std::collections::VecDeque::new();
    let mut consumed = 0;
    for _ in 0..input.len().min(work) {
        let event = input.pop_front().expect("bounded ingress pass");
        if ingress_delayed(&event, &blocked, &blocked_control, message_bytes) {
            delayed.push_back(event);
            continue;
        }
        let size = event_bytes(&event);
        let key = event_key(&event);
        match handle(event) {
            Ok(()) => consumed += size,
            Err(event) => {
                blocked.insert(key);
                if priority_control(&event, message_bytes) {
                    blocked_control.insert(key);
                }
                delayed.push_back(*event);
            }
        }
    }
    if !delayed.is_empty() {
        // Rotate a blocked peer's untouched suffix with the events already
        // delayed this pass. Rotating only the visited prefix lets newer
        // movement inputs overtake older ones at the work-budget boundary.
        for _ in 0..input.len() {
            let event = input.pop_front().expect("bounded retained ingress");
            if ingress_delayed(&event, &blocked, &blocked_control, message_bytes) {
                delayed.push_back(event);
            } else {
                input.push_back(event);
            }
        }
        input.append(&mut delayed);
    }
    consumed
}

fn ingress_delayed(
    event: &NetworkEvent,
    blocked: &std::collections::BTreeSet<SessionKey>,
    blocked_control: &std::collections::BTreeSet<SessionKey>,
    message_bytes: usize,
) -> bool {
    let key = event_key(event);
    if !blocked.contains(&key)
        || matches!(
            event,
            NetworkEvent::Terminated { .. } | NetworkEvent::ReliableBatchAdmission { .. }
        )
    {
        return false;
    }
    blocked_control.contains(&key) || !priority_control(event, message_bytes)
}

/// Source movement/cancellation can interrupt an active action even when an
/// earlier unaccepted ordinary request from the same peer is waiting. Kernel
/// authorization still rejects any older action that this control supersedes.
fn priority_control(event: &NetworkEvent, limit: usize) -> bool {
    let NetworkEvent::Message { message, .. } = event else {
        return false;
    };
    use bace_wire::opcode::GameActionType as A;
    bace_wire::GameActionEnvelope::decode(&message.bytes, limit).is_ok_and(|input| {
        matches!(
            input.action,
            A::Jump
                | A::JumpNonAutonomous
                | A::MoveToState
                | A::AutonomousPosition
                | A::CancelAttack
        )
    })
}

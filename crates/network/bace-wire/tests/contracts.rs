//! Source-derived vectors for ACE 47edade3 GameActionAbandonContract,
//! GameEventSendClientContractTracker{,Table} and HashComparer(32).
use bace_wire::{
    ContractEvent, ContractTracker, UiAction, UiInput, WireError, opcode::GameActionType,
};
const TRACKER: ContractTracker = ContractTracker {
    version: 2,
    id: 1,
    stage: 7,
    time_when_done: 1.5,
    time_when_repeats: 0.,
};

#[test]
fn abandon_is_one_dword_and_delete_carries_two_dword_flags() {
    let op = GameActionType::AbandonContract;
    assert_eq!(op.0, 0x316);
    assert!(UiInput::decode(op, &[1, 0, 0], 4).is_err());
    assert_eq!(
        UiInput::decode(op, &[1, 0, 0, 0, 77], 5).unwrap(),
        UiInput {
            action: UiAction::AbandonContract(1),
            trailing_bytes: 1
        }
    );
    let delete = ContractEvent::Update {
        tracker: TRACKER,
        delete: true,
        display: false,
    };
    assert_eq!(
        delete.encode(0x50000001, 9, 51),
        Err(WireError::LimitExceeded)
    );
    assert_eq!(
        delete.encode(0x50000001, 9, 52).unwrap(),
        [
            0xb0, 0xf7, 0, 0, 1, 0, 0, 0x50, 9, 0, 0, 0, 0x15, 3, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 7,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0xf8, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0
        ]
    );
}
#[test]
fn table_orders_bucket_then_key_and_repeats_each_id_without_flags() {
    let rows = [
        ContractTracker { id: 33, ..TRACKER },
        TRACKER,
        ContractTracker { id: 32, ..TRACKER },
    ];
    let bytes = ContractEvent::Table(&rows).encode(1, 3, 116).unwrap();
    assert_eq!(
        &bytes[..20],
        &[
            0xb0, 0xf7, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0x14, 3, 0, 0, 3, 0, 32, 0
        ]
    );
    assert_eq!(bytes.len(), 116);
    for (row, id) in bytes[20..].chunks_exact(32).zip([32, 1, 33]) {
        assert_eq!(&row[..12], &[id, 0, 0, 0, 2, 0, 0, 0, id, 0, 0, 0]);
    }
    assert!(
        ContractEvent::Table(&[TRACKER; 2])
            .encode(1, 2, 4096)
            .is_err()
    );
    assert!(
        ContractEvent::Table(&[TRACKER; 101])
            .encode(1, 2, 4096)
            .is_err()
    );
}

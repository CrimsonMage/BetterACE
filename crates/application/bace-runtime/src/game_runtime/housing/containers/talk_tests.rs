use super::*;

#[test]
fn chest_talk_is_a_private_system_message_between_contents_and_use_done() {
    let binding = CharacterBinding {
        actor: EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(1),
    };
    let panel = Panel {
        children: vec![],
        appearance: None,
    };
    let render = |open, close_only| {
        ContainerOutput {
            activation_talk: Some("Echo"),
            id: EntityId(2),
            close_only,
            binding,
            open: Some(open),
            panel: Some(&panel),
        }
        .render(
            &mut bace_replication::EventSequencer::new(binding, 1),
            &mut Sequences::new(256).unwrap(),
            &mut BTreeMap::new(),
            None,
            4096,
        )
        .unwrap()
        .messages
    };
    let messages = render(true, false);
    assert_eq!(messages.len(), 3);
    // ACE GameMessageSystemChat writes F7E0, a padded String16 and Broadcast (0).
    assert_eq!(messages[1].bytes, b"\xe0\xf7\0\0\x04\0Echo\0\0\0\0\0\0");
    for i in [0, 2] {
        assert_eq!(
            &messages[i].bytes[..4],
            &bace_wire::opcode::GameMessageOpcode::GameEvent
                .0
                .to_le_bytes()
        );
    }
    assert_eq!(render(false, false).len(), 2);
    assert_eq!(render(false, true).len(), 1);
}

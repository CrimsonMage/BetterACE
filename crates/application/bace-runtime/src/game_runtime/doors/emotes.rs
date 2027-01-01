//! ACE EmoteManager.OnUse / LocalBroadcast. Authored doors only have a
//! single, unconditional prompt. Resets and scripted state are not uses.
use bace_content::WeenieV1;
use bace_replication::ReplicationMessage;
use bace_wire::{ChatMessage, ChatMessageType};

/// Door.SetEphemeralValues and Chest.SetEphemeralValues both OR in Use.
/// String17 stays private. It must never enter the observer LocalBroadcast.
pub(super) fn activation_talk(source: &WeenieV1) -> Option<&str> {
    let p = &source.properties;
    if !matches!(source.weenie_type, 19 | 20)
        || p.ints.iter().any(|v| v.id == 119 && v.value == 0)
        || !p.ints.iter().any(|v| v.id == 83 && v.value & 0x10 != 0)
    {
        return None;
    }
    p.strings
        .iter()
        .find(|v| v.id == 17)
        .map(|v| v.value.as_str())
        .filter(|text| !text.is_empty() && text.len() <= 4096 && !text.contains('\0'))
}

pub(super) fn door_use(source: &WeenieV1) -> Result<Option<ReplicationMessage>, String> {
    let mut sets = source
        .properties
        .emotes
        .iter()
        .filter(|set| set.category == 7);
    if sets.next().is_none_or(|set| set.probability != 1.) || sets.next().is_some() {
        return Ok(None);
    }
    let [action] = bace_emotes::NativeProgram::immediate_broadcasts(source, 7, 0.) else {
        return Ok(None);
    };
    let bytes = ChatMessage::System {
        text: action.message.as_deref().ok_or("missing door broadcast")?,
        chat_type: ChatMessageType::Broadcast as u32,
    }
    .encode()
    .map_err(|e| e.to_string())?;
    Ok(Some(ReplicationMessage { queue: 9, bytes }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::{Emote, EmoteAction, Property};
    #[test]
    fn door_use_broadcast_is_wire_exact_and_never_runs_disallowed_actions() {
        let mut source = WeenieV1 {
            schema_version: 1,
            weenie_id: 14467,
            class_name: "door".into(),
            weenie_type: 19,
            last_modified: None,
            properties: Default::default(),
        };
        source.properties.emotes.push(Emote {
            category: 7,
            probability: 1.,
            actions: vec![EmoteAction {
                r#type: 17,
                message: Some("Open".into()),
                ..Default::default()
            }],
            ..Default::default()
        });
        let projected = door_use(&source).unwrap().unwrap();
        assert_eq!(projected.queue, 9);
        // ACE GameMessageSystemChat: F7E0, padded String16, ChatMessageType.Broadcast.
        assert_eq!(projected.bytes, b"\xe0\xf7\0\0\x04\0Open\0\0\0\0\0\0");
        source.properties.ints.push(Property {
            id: 83,
            value: 0x800,
        });
        assert!(door_use(&source).unwrap().is_none());
        source.properties.ints.clear();
        source.properties.emotes[0].actions[0].delay = 2.;
        assert!(door_use(&source).unwrap().is_none());
    }

    #[test]
    fn activation_talk_requires_an_active_door_or_chest_and_bounded_text() {
        let mut source = WeenieV1 {
            schema_version: 1,
            weenie_id: 8513,
            class_name: "door".into(),
            weenie_type: 19,
            last_modified: None,
            properties: Default::default(),
        };
        source.properties.strings.push(Property {
            id: 17,
            value: "Echo".into(),
        });
        assert_eq!(activation_talk(&source), None);
        source.properties.ints.push(Property { id: 83, value: 16 });
        assert_eq!(activation_talk(&source), Some("Echo"));
        source.weenie_type = 57;
        assert_eq!(activation_talk(&source), None);
        source.weenie_type = 20;
        source.properties.ints.push(Property { id: 119, value: 0 });
        assert_eq!(activation_talk(&source), None);
        source.properties.ints[1].value = 1;
        source.properties.ints[0].value = 65552;
        assert_eq!(activation_talk(&source), Some("Echo"));
        source.properties.strings[0].value = "x".repeat(4097);
        assert_eq!(activation_talk(&source), None);
    }

    #[test]
    #[ignore = "requires the accepted BACE_WORLD_MANIFEST"]
    fn authored_doors_and_item_broadcasts_project_from_the_current_pack() {
        use bace_storage_codec::{PackKey, PackLookup};
        let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let g = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        let lookup = |id| {
            let PackLookup::Record(record) = g.lookup(PackKey { namespace: 1, id }).unwrap() else {
                panic!("missing fixture {id}");
            };
            bace_content_tools::decode(record.bytes()).unwrap()
        };
        for id in [14467, 15301, 22615, 25581, 25582] {
            let message = door_use(&lookup(id)).unwrap().expect("LocalBroadcast");
            assert_eq!(message.queue, 9);
            assert_eq!(&message.bytes[..4], &[0xe0, 0xf7, 0, 0]);
        }
        for id in [8513, 9028, 9029, 9030, 8374, 9104, 10935, 35405] {
            let source = lookup(id);
            assert!(
                activation_talk(&source).is_some(),
                "missing private talk {id}"
            );
            assert!(door_use(&source).unwrap().is_none(), "public talk {id}");
        }
        for id in [14538, 14539, 14540, 14541] {
            // These chests declare CastSpell and have no Use response.
            assert!(door_use(&lookup(id)).unwrap().is_none());
        }
        let coin = lookup(27435);
        for category in [10, 25, 26] {
            assert_eq!(
                bace_emotes::NativeProgram::immediate_broadcasts(&coin, category, 0.1).len(),
                2
            );
        }
        let mask = lookup(21373);
        let pick = |roll| {
            bace_emotes::NativeProgram::immediate_broadcasts(&mask, 10, roll)[0]
                .message
                .as_deref()
                .unwrap()
        };
        assert!(pick(0.24).starts_with("Energy lashes"));
        assert!(pick(0.25).starts_with("You reach down"));
        assert!(pick(0.75).starts_with("As you pickup"));
    }
}

use super::*;
use bace_storage_codec::{PackKey, PackLookup, PackRecord};
use bace_wire::{GameEventEnvelope, opcode::GameEventType};

fn barber_record() -> PackRecord {
    // Use the complete paid Ealdred hand-in chain on the known Holtburg
    // fixture actor. The private overlay leaves the approved pack untouched.
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let load = |id| {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing template {id}")
        };
        bace_content_tools::decode(record.bytes()).unwrap()
    };
    let mut alcott = load(44895);
    let ealdred = load(42720);
    for id in 42720..=42723 {
        let barber = load(id);
        let yes = barber
            .properties
            .emotes
            .iter()
            .find(|em| em.category == 22 && em.quest.as_deref() == Some("MMDyesno"))
            .unwrap();
        assert_eq!(
            yes.actions.iter().map(|a| a.r#type).collect::<Vec<_>>(),
            [12, 74, 10, 101]
        );
        assert_eq!(yes.actions[1].weenie_class_id, Some(20630));
        assert_eq!(yes.actions[1].stack_size, Some(1));
    }
    alcott.properties.emotes = ealdred.properties.emotes;
    PackRecord {
        key: PackKey {
            namespace: 1,
            id: 44895,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&alcott).unwrap()),
    }
}

fn event(client: &client::Client, actor: u32, kind: GameEventType) -> Option<&[u8]> {
    client.messages.iter().find_map(|message| {
        let e = GameEventEnvelope::decode(&message.bytes, 1024).ok()?;
        (message.queue == 9 && e.object_id == actor && e.event == kind).then_some(e.payload)
    })
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted native pack"]
async fn holtburg_barber_mmd_confirmation_updates_model_and_survives_save() {
    let (mut f, barber) = Box::pin(alcott_with_funds(vec![barber_record()], Some(20630))).await;
    let actor = f.binding.actor.0;
    let note = f
        .runtime
        .saves()
        .inventory_baselines(actor)
        .into_iter()
        .find(|v| v.entity.state.weenie_id == 20630)
        .unwrap()
        .entity
        .object_id;
    let stack = |f: &EnteredFixture| {
        f.runtime
            .saves()
            .inventory_baselines(actor)
            .into_iter()
            .find(|v| v.entity.object_id == note)
            .and_then(|v| {
                v.entity
                    .state
                    .properties
                    .ints
                    .iter()
                    .find(|p| p.id == 12)
                    .map(|p| p.value)
            })
            .unwrap_or_default()
    };
    assert_eq!(stack(&f), 100);
    let old =
        crate::ui_saves::barber_appearance(f.runtime.saves().baseline(actor).unwrap().0).unwrap();
    let current = old
        .fields
        .iter()
        .copied()
        .chain([0, 0])
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let before = f
        .runtime
        .visibility
        .service
        .registered_object_description(f.binding.actor)
        .unwrap();
    let give = [barber, note, 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    send_action(&mut f, 2, GameActionType::GiveObjectRequest, &give);
    let prompt = GameEventType::CharacterConfirmationRequest;
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut f.runtime, &mut f.client, |_, client| {
            event(client, actor, prompt).is_some()
        }),
    )
    .await
    .expect("barber confirmation");
    assert_eq!(stack(&f), 100);
    let mut question = bace_wire::Reader::new(event(&f.client, actor, prompt).unwrap());
    assert_eq!(question.u32().unwrap(), 7);
    let answer = [7, question.u32().unwrap(), 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    send_action(&mut f, 3, GameActionType::ConfirmationResponse, &answer);
    let start = GameEventType::StartBarber;
    let key = f.key;
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            assert_eq!(runtime.social_failure(key), None);
            event(client, actor, start).is_some()
        }),
    )
    .await
    .expect("barber start");
    assert_eq!(stack(&f), 99);
    assert_eq!(event(&f.client, actor, start).unwrap(), current);
    let saved = f.runtime.saves().baseline(actor).unwrap().0;
    let int = |id| {
        saved
            .player
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .value
    };
    let chargen = f.runtime.character_assets.as_ref().unwrap().char_gen();
    let sex = &chargen.heritage_groups[&(int(188) as u32)].genders[&int(113)];
    let color = sex
        .eye_colors
        .iter()
        .copied()
        .find(|c| *c != old.fields[12])
        .unwrap();
    let mut change = current.clone();
    change[48..52].copy_from_slice(&color.to_le_bytes());
    let messages = f.client.messages.len();
    send_action(&mut f, 4, GameActionType::FinishBarber, &change);
    send_action(&mut f, 5, GameActionType::FinishBarber, &current);
    let visual = |message: &bace_transport::ReceivedMessage| {
        message.queue == 10
            && message
                .bytes
                .starts_with(&GameMessageOpcode::ObjDescEvent.0.to_le_bytes())
            && message.bytes.get(4..8) == Some(actor.to_le_bytes().as_slice())
    };
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            client.messages[messages..].iter().any(visual)
                && runtime
                    .saves()
                    .baseline(actor)
                    .and_then(|(p, _, _)| crate::ui_saves::barber_appearance(p))
                    .is_some_and(|cut| cut.fields[12] == color)
        }),
    )
    .await
    .expect("barber visual and routine save");
    let after = f
        .runtime
        .visibility
        .service
        .registered_object_description(f.binding.actor)
        .unwrap();
    assert_ne!(before.model, after.model);
    assert_eq!(
        before.physics.options.children,
        after.physics.options.children
    );
    assert_eq!(
        f.client.messages[messages..]
            .iter()
            .filter(|m| visual(m))
            .count(),
        1
    );
    let saved = f
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode(&saved.bytes).unwrap();
    assert_eq!(
        crate::ui_saves::restore_ui(&saved)
            .unwrap()
            .barber
            .unwrap()
            .fields[12],
        color
    );
    f.shutdown().await;
}

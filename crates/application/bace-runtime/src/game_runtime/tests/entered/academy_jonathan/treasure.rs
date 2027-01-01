//! Exercise real CreateTreasure rows without changing live templates. Only the
//! isolated fixture redirects Alcott's Use emote to the three reward classes.
use super::*;
use bace_storage_codec::{ItemSaveV5, PackKey, PackLookup, PackRecord};

fn treasure_fixture() -> (PackRecord, Vec<bace_content::EmoteAction>) {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let template = |id| {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing NPC {id}");
        };
        bace_content_tools::decode(record.bytes()).unwrap()
    };
    let actions: Vec<_> = [6386, 22257, 23317, 25715]
        .into_iter()
        .flat_map(|id| template(id).properties.emotes)
        .flat_map(|emote| emote.actions)
        .filter(|action| action.r#type == 56)
        .collect();
    assert_eq!(actions.len(), 53);
    let mut alcott = template(44895);
    alcott.properties.emotes = vec![bace_content::Emote {
        category: 7,
        probability: 1.0,
        actions: [(4, 1, 6), (4, 2, 5), (6, 2, 3)]
            .into_iter()
            .map(|(tier, category, class)| {
                let mut row = actions
                    .iter()
                    .find(|row| {
                        row.wealth_rating == Some(tier)
                            && row.treasure_type == Some(category)
                            && row.treasure_class == Some(class)
                    })
                    .unwrap()
                    .clone();
                row.delay = 0.0;
                row.legacy_order = None;
                row
            })
            .collect(),
        ..Default::default()
    }];
    (
        PackRecord {
            key: PackKey {
                namespace: 1,
                id: 44895,
            },
            schema: 1,
            value: Some(bace_content_tools::compile_template(&alcott).unwrap()),
        },
        actions,
    )
}

// AssignMagic sets UiEffects.Magical (18) and ItemMaxMana (108), even
// when the weapon rolls no optional enchantment. Ordinary items clear mana.
fn is_magic(item: &bace_content::WeenieV1) -> bool {
    item.properties
        .ints
        .iter()
        .any(|p| p.id == 18 && p.value & 1 != 0)
        && item.properties.ints.iter().any(|p| p.id == 108)
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn npc_create_treasure_mutates_and_delivers_three_persisted_rewards() {
    let (override_record, actions) = treasure_fixture();
    let (mut fixture, alcott) = Box::pin(alcott_fixture_with_records(vec![override_record])).await;
    let actor = fixture.binding.actor.0;
    // Exercise every authored set of terms against the shared cold DAT assets.
    let stream = fixture
        .runtime
        .bootstrap
        .random
        .root()
        .event_stream([7; 16], bace_random::Domain::OrdinaryLoot)
        .unwrap();
    for (index, row) in actions.into_iter().enumerate() {
        let ticket = index as u64 + 1;
        let mut random = stream.fork(b"npc-create-treasure", ticket).unwrap();
        let (item, grant) = bace_loot::create_emote_treasure(
            ticket,
            row.wealth_rating.unwrap(),
            row.treasure_type.unwrap(),
            row.treasure_class.unwrap(),
            &fixture.runtime.assets.npc_treasure,
            &mut random,
        )
        .unwrap_or_else(|error| panic!("row {index}: {error:?}"));
        assert_eq!(is_magic(&item), row.treasure_type == Some(2));
        assert!(grant.matches(
            ticket,
            row.wealth_rating.unwrap(),
            row.treasure_type.unwrap(),
            row.treasure_class.unwrap(),
            item.weenie_id
        ));
    }
    let initial: std::collections::BTreeSet<_> = fixture
        .runtime
        .saves()
        .inventory_baselines(actor)
        .iter()
        .map(|i| i.entity.object_id)
        .collect();
    let start = fixture.client.messages.len();
    send_action(&mut fixture, 2, GameActionType::Use, &alcott.to_le_bytes());
    tokio::time::timeout(
        Duration::from_secs(40),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                assert_eq!(runtime.npc_failure(), None);
                runtime.saves().inventory_count(actor) == initial.len() + 3
                    && runtime
                        .saves()
                        .inventory_baselines(actor)
                        .iter()
                        .filter(|i| !initial.contains(&i.entity.object_id))
                        .all(|i| client.has_create(i.entity.object_id, start))
            },
        ),
    )
    .await
    .expect("three inventory grants and creates");
    let received: Vec<_> = fixture
        .runtime
        .saves()
        .inventory_baselines(actor)
        .into_iter()
        .filter(|i| !initial.contains(&i.entity.object_id))
        .collect();
    assert_eq!(received.len(), 3);
    assert_eq!(
        received
            .iter()
            .filter(|i| is_magic(&i.entity.state))
            .count(),
        2
    );
    for item in received {
        let row = fixture
            .runtime
            .bootstrap
            .store
            .load(item.entity.object_id)
            .await
            .unwrap()
            .unwrap();
        let saved = ItemSaveV5::decode(&row.bytes).unwrap();
        assert_eq!(saved.entity, item.entity);
        assert_eq!(Some(&saved.placement), item.placement.as_ref());
    }
    fixture.shutdown().await;
}

//! Pinned ACE Player_House.HandleActionAddGuest / ModifyStorage / RemoveGuest,
//! Hook.ActOnUse, Hooker.CheckUseRequirements and GameMessageSound.cs.
//! The plot is synthetic. Both clients, permissions, item, and travel use
//! normal service admission, saves, simulation and retail UDP messages.
use super::*;
use crate::game_runtime::housing::{
    containers::tests::{container_positions, with_container},
    tests::{event, nearby_dwelling, request},
};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use bace_wire::opcode::{GameActionType as A, GameEventType as E, GameMessageOpcode as M};

fn action(op: A, name: Option<&str>, words: &[u32]) -> Vec<u8> {
    let mut bytes = bace_wire::Writer::new();
    if let Some(name) = name {
        bytes.string16(name).unwrap();
    }
    for &word in words {
        bytes.u32(word);
    }
    bace_wire::GameActionEnvelope {
        sequence: 2,
        action: op,
        payload: &bytes.into_bytes(),
    }
    .encode(4096)
    .unwrap()
}

fn seen(peer: &client::Client, start: usize, kind: E) -> bool {
    peer.messages[start..].iter().any(|m| event(&m.bytes, kind))
}

fn has_text(peer: &client::Client, start: usize, text: &str) -> bool {
    peer.messages[start..]
        .iter()
        .any(|m| m.queue == 9 && m.bytes.windows(text.len()).any(|b| b == text.as_bytes()))
}

async fn mount_item(f: &mut EnteredFixture, crystal: u32, hook: u32, template: u32) -> u32 {
    let owner = f.binding.actor;
    let key = f.key;
    let owned = f.runtime.online_saves.inventory_baselines(owner.0);
    let purse = owned
        .iter()
        .find(|row| {
            row.entity.state.weenie_id == 273
                && row
                    .entity
                    .state
                    .properties
                    .ints
                    .iter()
                    .any(|p| p.id == 12 && p.value == 100)
        })
        .unwrap()
        .entity
        .object_id;
    let item = owned
        .iter()
        .find(|row| row.entity.state.weenie_id == template)
        .unwrap()
        .entity
        .object_id;
    request(f, A::LoginComplete, &[]);
    poll_until(&mut f.runtime, &mut f.client, |r, _| {
        r.visibility.service.knows(key, EntityId(crystal))
            && r.visibility.service.knows(key, EntityId(hook))
            && r.visibility
                .service
                .test_accepted_view(owner)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let first = f.client.messages.len();
    request(f, A::DoAllegianceHouseAction, &[1]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key) && seen(c, first, E::WeenieError)
    })
    .await;
    // YouAreNotInAllegiance. A nonmember cannot query an owner's list.
    assert!(
        f.client.messages[first..]
            .iter()
            .any(|m| event(&m.bytes, E::WeenieError) && m.bytes[16..20] == 0x414_u32.to_le_bytes())
    );
    assert!(!seen(&f.client, first, E::UpdateHAR));
    for (op, args, expected) in [
        (A::Use, &[crystal][..], E::HouseProfile),
        (A::BuyHouse, &[crystal, 1, purse], E::HouseData),
        (A::Use, &[hook], E::ViewContents),
        (
            A::PutItemInContainer,
            &[item, hook, 0],
            E::InventoryPutObjInContainer,
        ),
        (A::NoLongerViewingContents, &[hook], E::CloseGroundContainer),
        (A::SetHooksVisibility, &[0], E::UpdateHAR),
    ] {
        eprintln!("owner action {op:?} waiting for {expected:?}");
        let start = f.client.messages.len();
        request(f, op, args);
        poll_until(&mut f.runtime, &mut f.client, |r, c| {
            assert_eq!(r.inventory_failure(key), None);
            assert!(!seen(c, start, E::InventoryServerSaveFailed));
            !r.housing.blocks(key) && !r.inventory_ingress_blocked(key) && seen(c, start, expected)
        })
        .await;
    }
    item
}

async fn grant(
    f: &mut EnteredFixture,
    guest: &mut client::Client,
    named: bool,
    op: A,
    notice: &str,
    expected: Option<bool>,
) {
    let first = f.client.messages.len();
    let second = guest.messages.len();
    let key = f.key;
    let bytes = action(op, named.then_some("eNtrytwo"), &[]);
    f.client.send_message_on_queue(&f.runtime, key, 3, &bytes);
    eprintln!("owner action {op:?}, guest expects {notice}");
    poll_until_pair(&mut f.runtime, &mut f.client, guest, |r, c, g| {
        !r.housing.blocks(key) && seen(c, first, E::UpdateHAR) && has_text(g, second, notice)
    })
    .await;
    let list = &f.client.messages[first..]
        .iter()
        .find(|m| event(&m.bytes, E::UpdateHAR))
        .unwrap()
        .bytes;
    assert_eq!(&list[28..30], &u16::from(expected.is_some()).to_le_bytes());
    if let Some(storage) = expected {
        assert_eq!(&list[36..40], &u32::from(storage).to_le_bytes());
        assert_eq!(&list[40..50], b"\x08\x00Entrytwo");
    }
}

async fn guest_use(
    f: &mut EnteredFixture,
    guest: &mut client::Client,
    key: SessionKey,
    id: u32,
    view: bool,
) -> usize {
    let start = guest.messages.len();
    eprintln!("guest uses {id:x}, view {view}");
    guest.send_message_on_queue(&f.runtime, key, 3, &action(A::Use, None, &[id]));
    poll_until_pair(&mut f.runtime, &mut f.client, guest, |r, _, g| {
        !r.housing.blocks(key) && seen(g, start, E::UseDone)
    })
    .await;
    assert_eq!(seen(guest, start, E::ViewContents), view);
    start
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn authenticated_guest_permissions_and_mounted_soundmaker() {
    let (mut records, area, house, crystal) = nearby_dwelling();
    let chest = crystal + 1;
    let hook = crystal + 2;
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let [storage_position, hook_position] = container_positions(&generation, area);
    with_container(&mut records, house, crystal, chest, 9687, storage_position);
    with_container(&mut records, house, crystal, hook, 11697, hook_position);
    let boot = storage_position.1 + bace_geometry::Vec3::new(-1.2, -1.05, 0.);
    with_container(
        &mut records,
        house,
        crystal,
        crystal + 3,
        10707,
        (storage_position.0, boot),
    );
    let mut f = Box::pin(fixture_with_starting_weapon(
        records,
        area,
        false,
        false,
        None,
        [273, 11935],
        None,
        4,
        None,
        None,
    ))
    .await;
    let item = Box::pin(mount_item(&mut f, crystal, hook, 11935)).await;
    let sound = [M::Sound.0, hook, 1, 1f32.to_bits()]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let key = f.key;
    // Direct owner commands still require allegiance membership on a no-op.
    let start = f.client.messages.len();
    request(&mut f, A::ModifyAllegianceGuestPermission, &[0]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key) && seen(c, start, E::WeenieError)
    })
    .await;
    assert!(
        f.client.messages[start..]
            .iter()
            .any(|m| event(&m.bytes, E::WeenieError) && m.bytes[16..20] == 0x414_u32.to_le_bytes())
    );
    let start = f.client.messages.len();
    request(&mut f, A::Use, &[hook]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && seen(c, start, E::UseDone)
            && c.messages[start..]
                .iter()
                .any(|m| m.queue == 10 && m.bytes == sound)
    })
    .await;
    assert!(!seen(&f.client, start, E::ViewContents));
    let owner = f
        .runtime
        .visibility
        .service
        .test_accepted_view(f.binding.actor)
        .unwrap();
    let position = bace_content::Position {
        obj_cell_id: owner.cell,
        position_x: owner.position[0],
        position_y: owner.position[1],
        position_z: owner.position[2],
        rotation_w: 1.,
        ..Default::default()
    };
    let (mut guest, key, id, _, _) = Box::pin(inventory::enter_second_player_at(
        &mut f,
        false,
        Some(position),
    ))
    .await;
    guest.send_message_on_queue(&f.runtime, key, 3, &action(A::LoginComplete, None, &[]));
    poll_until_pair(&mut f.runtime, &mut f.client, &mut guest, |r, _, _| {
        r.visibility.service.knows(key, EntityId(chest))
            && r.visibility.service.knows(key, EntityId(hook))
            && r.visibility
                .service
                .test_accepted_view(id)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let denied = guest_use(&mut f, &mut guest, key, hook, false).await;
    assert!(!guest.messages[denied..].iter().any(|m| m.bytes == sound));
    assert!(
        guest.messages[denied..]
            .iter()
            .any(|m| event(&m.bytes, E::WeenieError) && m.bytes[16..20] == 0x516_u32.to_le_bytes())
    );
    grant(
        &mut f,
        &mut guest,
        true,
        A::AddPermanentGuest,
        "has added you to their house guest list.",
        Some(false),
    )
    .await;
    let denied = guest_use(&mut f, &mut guest, key, chest, false).await;
    assert!(seen(&guest, denied, E::CommunicationTransientString));
    let first = f.client.messages.len();
    let second = guest_use(&mut f, &mut guest, key, hook, false).await;
    assert!(!has_text(&guest, second, "unavailable"));
    assert!(!seen(&guest, second, E::WeenieError));
    let heard = |c: &client::Client, start: usize| {
        c.messages[start..]
            .iter()
            .any(|m| m.queue == 10 && m.bytes == sound)
    };
    poll_until_pair(
        &mut f.runtime,
        &mut f.client,
        &mut guest,
        |_, owner, visitor| heard(owner, first) && heard(visitor, second),
    )
    .await;
    assert!(!guest.has_create(item, 0));
    grant(
        &mut f,
        &mut guest,
        false,
        A::AddAllStoragePermission,
        "has granted you access to their house storage.",
        Some(true),
    )
    .await;
    guest_use(&mut f, &mut guest, key, chest, true).await;
    grant(
        &mut f,
        &mut guest,
        false,
        A::RemoveAllStoragePermission,
        "has revoked access to their house storage.",
        Some(false),
    )
    .await;
    let denied = guest_use(&mut f, &mut guest, key, chest, false).await;
    assert!(seen(&guest, denied, E::CommunicationTransientString));
    let departure = guest.messages.len();
    grant(
        &mut f,
        &mut guest,
        true,
        A::RemovePermanentGuest,
        "has removed you from their house guest list.",
        None,
    )
    .await;
    poll_until_pair(&mut f.runtime, &mut f.client, &mut guest, |_, _, g| {
        g.messages[departure..]
            .iter()
            .any(|m| m.bytes.starts_with(&M::PlayerTeleport.0.to_le_bytes()))
    })
    .await;
    guest.send_message_on_queue(&f.runtime, key, 3, &action(A::LoginComplete, None, &[]));
    poll_until_pair(&mut f.runtime, &mut f.client, &mut guest, |r, _, g| {
        has_text(g, departure, "has booted you from their house.")
            && r.visibility
                .service
                .test_accepted_view(id)
                .is_some_and(|v| {
                    !v.held
                        && (v.position[0] - boot.x).abs() < 0.1
                        && (v.position[1] - boot.y).abs() < 0.1
                })
    })
    .await;
    let saved = f.runtime.bootstrap.store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&saved.bytes, None).unwrap();
    assert!(matches!(saved.placement,ItemPlacementV2::Contained{container,..} if container==hook));
    guest.disconnect(&f.runtime, key);
    f.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn authenticated_mounted_book_reads_pages_and_rejects_edits() {
    use bace_storage_codec::{PackKey, PackLookup};
    let (mut records, area, house, crystal) = nearby_dwelling();
    let hook = crystal + 1;
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let [_, position] = container_positions(&generation, area);
    with_container(&mut records, house, crystal, hook, 11697, position);
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 1,
            id: 364,
        })
        .unwrap()
    else {
        panic!("missing blank book")
    };
    let mut book = bace_content_tools::decode(record.bytes()).unwrap();
    // Mark only the private overlay's blank book as floor-mountable.
    crate::game_inventory::set(&mut book.properties.ints, 151, 1);
    book.properties.book_pages = ["First leaf", "Second leaf"]
        .into_iter()
        .map(|text| bace_content::BookPage {
            author_id: 0x50000001,
            author_name: Some("Fixture".into()),
            page_text: Some(text.into()),
            ..Default::default()
        })
        .collect();
    records.push(crate::game_runtime::housing::tests::pack_record(
        1,
        364,
        bace_content_tools::compile_template(&book).unwrap(),
    ));
    records.sort_by_key(|r| r.key);
    let mut f = Box::pin(fixture_with_starting_weapon(
        records,
        area,
        false,
        false,
        None,
        [273, 364],
        None,
        4,
        None,
        None,
    ))
    .await;
    let item = Box::pin(mount_item(&mut f, crystal, hook, 364)).await;
    let key = f.key;
    let start = f.client.messages.len();
    // Guessing a book GUID before successful use grants no read.
    request(&mut f, A::BookPageData, &[item, 1]);
    request(&mut f, A::Use, &[hook]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key) && seen(c, start, E::BookDataResponse) && seen(c, start, E::UseDone)
    })
    .await;
    assert!(!seen(&f.client, start, E::BookPageDataResponse));
    let start = f.client.messages.len();
    request(&mut f, A::BookDeletePage, &[item, 1]);
    request(&mut f, A::BookData, &[item]);
    request(&mut f, A::BookPageData, &[item, 1]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && seen(c, start, E::BookDataResponse)
            && seen(c, start, E::BookPageDataResponse)
    })
    .await;
    let messages = &f.client.messages[start..];
    let data = messages
        .iter()
        .find(|m| event(&m.bytes, E::BookDataResponse))
        .unwrap();
    assert_eq!(data.bytes[16..20], item.to_le_bytes());
    let page = messages
        .iter()
        .find(|m| event(&m.bytes, E::BookPageDataResponse))
        .unwrap();
    assert_eq!(page.bytes[16..24], [item, 1].map(u32::to_le_bytes).concat());
    assert!(page.bytes.windows(11).any(|v| v == b"Second leaf"));
    assert!(!seen(&f.client, start, E::ViewContents));
    assert!(!seen(&f.client, start, E::UseDone));
    assert!(!seen(&f.client, start, E::BookDeletePageResponse));
    // A changed access generation must not reopen the container on a page request.
    let start = f.client.messages.len();
    request(&mut f, A::SetHooksVisibility, &[1]);
    request(&mut f, A::BookPageData, &[item, 0]);
    request(&mut f, A::RequestFullGuestList, &[]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..]
                .iter()
                .filter(|m| event(&m.bytes, E::UpdateHAR))
                .count()
                >= 2
    })
    .await;
    assert!(!seen(&f.client, start, E::BookPageDataResponse));
    assert!(!seen(&f.client, start, E::ViewContents));
    let saved = f.runtime.bootstrap.store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&saved.bytes, None).unwrap();
    assert_eq!(saved.entity.state.properties.book_pages.len(), 2);
    f.shutdown().await;
}

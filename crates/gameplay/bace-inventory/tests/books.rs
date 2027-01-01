use bace_content::{Book, Property, WeenieV1};
use bace_gameplay_api::InventoryRejection as E;
use bace_inventory::books::{Author, Edit, apply};
use bace_types::EntityId;

fn book() -> WeenieV1 {
    let mut state = WeenieV1 {
        schema_version: 1,
        weenie_id: 364,
        class_name: "book".into(),
        weenie_type: 8,
        last_modified: None,
        properties: Default::default(),
    };
    state.properties.book = Some(Book {
        max_num_pages: 1,
        max_num_chars_per_page: 5,
    });
    state.properties.bools.push(Property {
        id: 22,
        value: true,
    });
    state
}
fn author(id: u32) -> Author<'static> {
    Author {
        id: EntityId(id),
        name: "Author",
        account: "same-account",
        staff: false,
    }
}
#[test]
fn edits_and_deletes_require_author_and_enforce_page_limits() {
    let mut b = book();
    apply(&mut b, author(10), Edit::Add).unwrap();
    assert_eq!(apply(&mut b, author(10), Edit::Add), Err(E::Capacity));
    let modify = |text: &str| Edit::Modify {
        index: 0,
        text: text.into(),
    };
    apply(&mut b, author(10), modify("Test!")).unwrap();
    let before = b.clone();
    assert_eq!(
        apply(&mut b, author(10), modify("abcdef")),
        Err(E::Capacity)
    );
    assert_eq!(
        apply(&mut b, author(11), modify("other")),
        Err(E::AccessDenied)
    );
    assert_eq!(
        apply(&mut b, author(11), Edit::Delete(0)),
        Err(E::AccessDenied)
    );
    assert_eq!(
        apply(&mut b, author(10), Edit::Delete(1)),
        Err(E::InvalidState)
    );
    assert_eq!(b, before);
    b.properties.book_pages[0].ignore_author = true;
    apply(&mut b, author(11), modify("other")).unwrap();
    assert_eq!(b.properties.book_pages[0].author_id, 11);
    apply(&mut b, author(11), Edit::Delete(0)).unwrap();
    assert!(b.properties.book_pages.is_empty());
    assert!(
        b.properties
            .ints
            .iter()
            .any(|p| p.id == 174 && p.value == 0)
    );
}
#[test]
fn inscription_is_owned_and_clearing_releases_all_scribe_metadata() {
    let mut b = book();
    let write = |text: &str| Edit::Inscribe(text.into());
    apply(&mut b, author(10), write("marked")).unwrap();
    let before = b.clone();
    assert_eq!(apply(&mut b, author(11), write("")), Err(E::AccessDenied));
    assert_eq!(b, before);
    apply(&mut b, author(10), write("")).unwrap();
    assert!(b.properties.strings.is_empty() && b.properties.instance_ids.is_empty());
    apply(&mut b, author(11), write("new")).unwrap();
    b.properties.bools.clear();
    assert_eq!(apply(&mut b, author(11), write("")), Err(E::AccessDenied));
}

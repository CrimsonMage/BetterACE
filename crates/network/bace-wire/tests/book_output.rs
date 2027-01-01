//! Hand-transcribed golden bodies from ACE 47edade3 GameEventBook*Response.cs.
//! Include opcode, event header, two page counts and String16L padding.
use bace_wire::{BookChange, BookDescription, BookEntry, BookEvent, WireError};

#[test]
fn book_header_page_flags_cp1252_and_masked_author() {
    let page = BookEntry {
        author: 4,
        name: "A",
        text: Some("é"),
        ignore_author: false,
    };
    let pages = [page];
    let event = BookEvent::Open(BookDescription {
        id: 3,
        max_pages: 10,
        max_chars: 255,
        pages: &pages,
        inscription: "",
        scribe: u32::MAX,
        scribe_name: "",
        ignore_author: true,
    });
    let expected=b"\xb0\xf7\0\0\x01\0\0\0\x02\0\0\0\xb4\0\0\0\x03\0\0\0\x0a\0\0\0\x0a\0\0\0\xff\0\0\0\x01\0\0\0\x04\0\0\0\x01\0A\0\x09\0beer good\0\x02\0\xff\xff\x01\0\0\0\x01\0\0\0\x01\0\xe9\0\0\0\0\0\0\0\0\0\0\0\0\0";
    assert_eq!(event.encode(1, 2, expected.len()).unwrap(), expected);
    assert_eq!(
        event.encode(1, 2, expected.len() - 1),
        Err(WireError::LimitExceeded)
    );
    let page = BookEvent::Page {
        book: 3,
        index: 0,
        entry: page,
    };
    let expected=b"\xb0\xf7\0\0\x01\0\0\0\x02\0\0\0\xb8\0\0\0\x03\0\0\0\0\0\0\0\x04\0\0\0\x01\0A\0\x12\0Password is cheese\x02\0\xff\xff\x01\0\0\0\0\0\0\0\x01\0\xe9\0";
    assert_eq!(page.encode(1, 2, expected.len()).unwrap(), expected);
}
#[test]
fn add_modify_and_delete_use_signed_page_index_and_dword_success() {
    for (kind, event) in [
        (BookChange::Add, 0xb6),
        (BookChange::Modify, 0xb5),
        (BookChange::Delete, 0xb7),
    ] {
        let response = BookEvent::Changed {
            book: 3,
            index: 4,
            kind,
            success: true,
        };
        assert_eq!(
            response.encode(1, 2, 28).unwrap(),
            [0xf7b0, 1, 2, event, 3, 4, 1]
                .map(u32::to_le_bytes)
                .concat()
        );
    }
}

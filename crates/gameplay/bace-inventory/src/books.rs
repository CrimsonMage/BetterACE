//! ACE 47edade3 WorldObjects/{Book,Player_Book,Player_Inventory}.cs.
//! Only the owning inventory may propose a durable edit. The page author and
//! scribe must match the authenticated character, independent of client text.
use crate::{InventoryProposal, InventoryView, ItemChange, actions::finish_proposal};
use bace_content::{BookPage, Property, WeenieV1};
use bace_gameplay_api::InventoryRejection as Error;
use bace_types::EntityId;

pub const PAGE_LIMIT: usize = 1024;
pub const TEXT_LIMIT: usize = 4096;
pub struct Author<'a> {
    pub id: EntityId,
    pub name: &'a str,
    pub account: &'a str,
    pub staff: bool,
}
pub enum Edit {
    Add,
    Modify { index: u32, text: String },
    Delete(u32),
    Inscribe(String),
}

impl InventoryView<'_> {
    pub fn propose_writing(
        &self,
        actor: EntityId,
        item: EntityId,
        revision: u64,
    ) -> Result<InventoryProposal, Error> {
        self.validate()?;
        let old = self.item(item)?;
        if self.owner(old)? != Some(actor) {
            return Err(Error::OwnershipMismatch);
        }
        if old.revision != revision {
            return Err(Error::StaleSnapshot);
        }
        if old.trade_reserved {
            return Err(Error::TradeReserved);
        }
        if old.active_pet {
            return Err(Error::ActivePet);
        }
        let mut after = old.clone();
        after.revision = old.revision.checked_add(1).ok_or(Error::Overflow)?;
        finish_proposal(
            self,
            actor,
            vec![ItemChange {
                before: Some(old.clone()),
                after,
            }],
            false,
        )
    }
}

fn set<T>(values: &mut Vec<Property<T>>, id: u32, value: T) {
    if let Some(p) = values.iter_mut().find(|p| p.id == id) {
        p.value = value
    } else {
        values.push(Property { id, value })
    }
}

pub fn apply(book: &mut WeenieV1, author: Author<'_>, edit: Edit) -> Result<(), Error> {
    let p = &mut book.properties;
    let flag = |id| p.bools.iter().any(|p| p.id == id && p.value);
    if let Edit::Inscribe(text) = edit {
        if !flag(22) || text.len() > TEXT_LIMIT || text.contains('\0') {
            return Err(Error::AccessDenied);
        }
        let string = |id| {
            p.strings
                .iter()
                .find(|s| s.id == id)
                .map_or("", |s| s.value.as_str())
        };
        let original = p.instance_ids.iter().find(|s| s.id == 7).map(|s| s.value);
        let blank =
            original.is_none() && string(8).trim().is_empty() && string(23).trim().is_empty();
        let owner = original.is_none_or(|id| id == author.id.0)
            && string(8) == author.name
            && string(23) == author.account;
        if !blank && !owner && !author.staff {
            return Err(Error::AccessDenied);
        }
        p.strings.retain(|p| !matches!(p.id, 7 | 8 | 23));
        p.instance_ids.retain(|p| p.id != 7);
        if !text.is_empty() {
            set(&mut p.strings, 7, text);
            set(&mut p.strings, 8, author.name.to_owned());
            set(&mut p.strings, 23, author.account.to_owned());
            set(&mut p.instance_ids, 7, author.id.0);
        }
        return Ok(());
    }
    if book.weenie_type != 8 {
        return Err(Error::AccessDenied);
    }
    let limits = p.book.as_ref().ok_or(Error::AccessDenied)?;
    let writable = |page: &BookPage| {
        page.ignore_author
            || author.staff
            || (page.author_id == author.id.0
                && page.author_name.as_deref() == Some(author.name)
                && page.author_account.as_deref() == Some(author.account))
    };
    let new_page = |text: String, ignore_author| BookPage {
        author_id: author.id.0,
        author_name: Some(author.name.to_owned()),
        author_account: Some(author.account.to_owned()),
        ignore_author,
        page_text: Some(text),
        legacy_page_id: None,
    };
    match edit {
        Edit::Add => {
            if p.book_pages.len() >= PAGE_LIMIT.min(limits.max_num_pages.max(0) as usize) {
                return Err(Error::Capacity);
            }
            p.book_pages.push(new_page(String::new(), flag(92)));
        }
        Edit::Modify { index, text } => {
            if text.len() > TEXT_LIMIT
                || text.contains('\0')
                || text.encode_utf16().count() > limits.max_num_chars_per_page.max(0) as usize
            {
                return Err(Error::Capacity);
            }
            let page = p
                .book_pages
                .get_mut(index as usize)
                .ok_or(Error::InvalidState)?;
            if !writable(page) {
                return Err(Error::AccessDenied);
            }
            let legacy = page.legacy_page_id;
            *page = new_page(text, page.ignore_author);
            page.legacy_page_id = legacy;
        }
        Edit::Delete(index) => {
            let page = p
                .book_pages
                .get(index as usize)
                .ok_or(Error::InvalidState)?;
            if !writable(page) {
                return Err(Error::AccessDenied);
            }
            p.book_pages.remove(index as usize);
        }
        Edit::Inscribe(_) => unreachable!("handled inscription"),
    }
    set(&mut p.ints, 174, p.book_pages.len() as i32);
    Ok(())
}

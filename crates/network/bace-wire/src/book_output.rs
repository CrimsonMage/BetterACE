//! Pinned ACE 47edade3 Network/GameEvent/Events/GameEventBook*Response.cs.
//! Private account names cannot be supplied by this projection.
use crate::{
    WireError, Writer,
    envelope::message_writer,
    opcode::{GameEventType as Event, GameMessageOpcode},
};

#[derive(Clone, Copy, Debug)]
pub struct BookEntry<'a> {
    pub author: u32,
    pub name: &'a str,
    pub text: Option<&'a str>,
    pub ignore_author: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct BookDescription<'a> {
    pub id: u32,
    pub max_pages: u32,
    pub max_chars: u32,
    pub pages: &'a [BookEntry<'a>],
    pub inscription: &'a str,
    pub scribe: u32,
    pub scribe_name: &'a str,
    pub ignore_author: bool,
}
#[derive(Clone, Copy, Debug)]
pub enum BookChange {
    Add,
    Modify,
    Delete,
}
#[derive(Clone, Copy, Debug)]
pub enum BookEvent<'a> {
    Open(BookDescription<'a>),
    Page {
        book: u32,
        index: u32,
        entry: BookEntry<'a>,
    },
    Changed {
        book: u32,
        index: u32,
        kind: BookChange,
        success: bool,
    },
}
fn write_page(w: &mut Writer, page: BookEntry<'_>, book: Option<bool>) -> Result<(), WireError> {
    w.u32(page.author);
    w.string16(page.name)?;
    w.string16(if book.is_some() {
        "beer good"
    } else {
        "Password is cheese"
    })?;
    w.u32(0xffff0002);
    let included = page.text.is_some() || book.is_none();
    w.u32(u32::from(included));
    w.u32(u32::from(book.unwrap_or(page.ignore_author)));
    if included {
        w.string16(page.text.unwrap_or_default())?;
    }
    Ok(())
}
impl BookEvent<'_> {
    pub fn encode(&self, actor: u32, sequence: u32, limit: usize) -> Result<Vec<u8>, WireError> {
        let event = match self {
            Self::Open(_) => Event::BookDataResponse,
            Self::Page { .. } => Event::BookPageDataResponse,
            Self::Changed { kind, .. } => match kind {
                BookChange::Add => Event::BookAddPageResponse,
                BookChange::Modify => Event::BookModifyPageResponse,
                BookChange::Delete => Event::BookDeletePageResponse,
            },
        };
        let mut w = message_writer(GameMessageOpcode::GameEvent);
        w.u32(actor);
        w.u32(sequence);
        w.u32(event.0);
        match self {
            Self::Open(book) => {
                if book.pages.len() > 1024
                    || book.max_pages > i32::MAX as u32
                    || book.max_chars > i32::MAX as u32
                {
                    return Err(WireError::LimitExceeded);
                }
                w.u32(book.id);
                w.u32(book.max_pages);
                w.u32(book.max_pages);
                w.u32(book.max_chars);
                w.u32(book.pages.len() as u32);
                for page in book.pages {
                    write_page(&mut w, *page, Some(book.ignore_author))?;
                    if w.position() > limit {
                        return Err(WireError::LimitExceeded);
                    }
                }
                w.string16(book.inscription)?;
                w.u32(if book.scribe == u32::MAX {
                    0
                } else {
                    book.scribe
                });
                w.string16(book.scribe_name)?;
            }
            Self::Page { book, index, entry } => {
                w.u32(*book);
                w.u32(*index);
                write_page(&mut w, *entry, None)?;
            }
            Self::Changed {
                book,
                index,
                success,
                ..
            } => {
                w.u32(*book);
                w.u32(*index);
                w.u32(u32::from(*success))
            }
        }
        if w.position() > limit {
            return Err(WireError::LimitExceeded);
        }
        Ok(w.into_bytes())
    }
}

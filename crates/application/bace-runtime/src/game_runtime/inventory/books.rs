//! Read owned books and books supplied by an authorized hook use. A separate
//! retained writer applies changes only to the authenticated owner's item.
use super::*;
use bace_content::WeenieV1;
use bace_inventory::books::{self, Author, Edit};
use bace_replication::InventoryProjection as P;
use bace_wire::{
    BookAction as A, BookChange, BookDescription, BookEntry, BookEvent, SimpleGameEvent,
    opcode::GameActionType as Op,
};

use super::edits::{EditKind, ItemEdit};

#[derive(Clone, Copy)]
pub(super) struct Response {
    pub(super) item: EntityId,
    change: Option<(BookChange, u32)>,
}
fn page(p: &bace_content::BookPage) -> BookEntry<'_> {
    BookEntry {
        author: p.author_id,
        name: p.author_name.as_deref().unwrap_or_default(),
        text: p.page_text.as_deref(),
        ignore_author: p.ignore_author,
    }
}
fn open<'a>(
    id: EntityId,
    book: &'a WeenieV1,
    pages: &'a [BookEntry<'a>],
) -> Result<BookEvent<'a>, String> {
    let p = &book.properties;
    let limits = p.book.as_ref().ok_or("missing book data")?;
    let string = |id| {
        p.strings
            .iter()
            .find(|s| s.id == id)
            .map_or("", |s| s.value.as_str())
    };
    Ok(BookEvent::Open(BookDescription {
        id: id.0,
        max_pages: limits.max_num_pages.max(0) as u32,
        max_chars: limits.max_num_chars_per_page.max(0) as u32,
        pages,
        inscription: string(7),
        scribe: p
            .instance_ids
            .iter()
            .find(|s| s.id == 7)
            .map_or(0, |s| s.value),
        scribe_name: string(8),
        ignore_author: p.bools.iter().any(|s| s.id == 92 && s.value),
    }))
}

impl GameRuntime {
    pub(in crate::game_runtime) fn handle_book_message(
        &mut self,
        key: SessionKey,
        message: &ReceivedMessage,
    ) -> Result<InventoryIngress, String> {
        use InventoryIngress as I;
        let max = self.limits.message_bytes;
        let Ok(e) = bace_wire::GameActionEnvelope::decode(&message.bytes, max) else {
            return Ok(I::Unsupported);
        };
        if !matches!(
            e.action,
            Op::BookData
                | Op::BookPageData
                | Op::BookAddPage
                | Op::BookModifyPage
                | Op::BookDeletePage
                | Op::SetInscription
                | Op::Use
        ) {
            return Ok(I::Unsupported);
        }
        let Some(binding) = self.players.entered_binding(key) else {
            return Ok(I::Unsupported);
        };
        let used = e.action == Op::Use;
        let request = if used {
            let Ok(id) = <[u8; 4]>::try_from(e.payload) else {
                return Ok(I::Unsupported);
            };
            A::BookData {
                book: u32::from_le_bytes(id),
            }
        } else {
            bace_wire::BookRequest::decode(e.action, e.payload, max, books::TEXT_LIMIT)
                .map_err(|e| format!("invalid writing request: {e:?}"))?
                .action
        };
        let item = EntityId(match request {
            A::BookData { book }
            | A::BookPageData { book, .. }
            | A::BookAddPage { book }
            | A::BookModifyPage { book, .. }
            | A::BookDeletePage { book, .. } => book,
            A::SetInscription { object, .. } => object,
        });
        let actor = binding.actor.0;
        let Some(saved) = self.online_saves.inventory_baseline(actor, item.0) else {
            return Ok(if used { I::Unsupported } else { I::Accepted });
        };
        let source = &saved.entity.state;
        // Direct page and writing requests can arrive without a preceding Use.
        // Treat restricted items like inaccessible inventory for these opcodes.
        if !used && self.item_denial(source, binding.actor, 31).is_some() {
            return Ok(I::Accepted);
        }
        if !matches!(request, A::SetInscription { .. })
            && (source.weenie_type != 8 || source.properties.book.is_none())
        {
            return Ok(if used { I::Unsupported } else { I::Accepted });
        }
        if self.inventory_ingress_blocked(key) || self.network_output.len() >= self.limits.messages
        {
            return Ok(I::Blocked);
        }
        let (change, edit) = match request {
            A::BookData { .. } => {
                let source = source.clone();
                self.read_book(key, item, &source, used)?;
                return Ok(I::Accepted);
            }
            A::BookPageData { page: index, .. } => {
                if let Some(entry) = source.properties.book_pages.get(index as usize).cloned() {
                    self.private_item_batch(
                        key,
                        &[P::Book(BookEvent::Page {
                            book: item.0,
                            index,
                            entry: page(&entry),
                        })],
                    )?;
                }
                return Ok(I::Accepted);
            }
            A::BookAddPage { .. } => (
                Some((BookChange::Add, source.properties.book_pages.len() as u32)),
                Edit::Add,
            ),
            A::BookDeletePage { page, .. } => {
                (Some((BookChange::Delete, page)), Edit::Delete(page))
            }
            A::BookModifyPage { page, text, .. } => (
                Some((BookChange::Modify, page)),
                Edit::Modify { index: page, text },
            ),
            A::SetInscription { text, .. } => (None, Edit::Inscribe(text)),
        };
        if self.inventory.edit.is_some() {
            return Ok(I::Blocked);
        }
        let Some(session) = self.sessions.get(&key) else {
            return Ok(I::Accepted);
        };
        let response = Response { item, change };
        let author = Author {
            id: binding.actor,
            name: &self
                .online_saves
                .baseline(actor)
                .ok_or("missing author")?
                .0
                .player
                .name,
            account: session.account.name.as_str(),
            staff: matches!(
                session.account.access_level,
                bace_auth::AccessLevel::Sentinel | bace_auth::AccessLevel::Admin
            ),
        };
        let revision = saved.entity.mutation_revision;
        let mut state = source.clone();
        let accepted = books::apply(&mut state, author, edit).is_ok();
        let readable = if accepted && change.is_some() {
            let pages: Vec<_> = state.properties.book_pages.iter().map(page).collect();
            open(item, &state, &pages)?.encode(actor, 0, max).is_ok()
        } else {
            true
        };
        if !accepted || !readable {
            self.book_result(key, response, false)?;
            return Ok(I::Accepted);
        }
        let command = InventoryCommand {
            correlation: self.token()?,
            kind: InventoryCommandKind::WriteItem {
                binding,
                sequence: message.sequence,
                item,
                revision,
            },
        };
        self.inventory.edit = Some(Box::new(ItemEdit::new(
            key,
            binding,
            EditKind::Write(response, Box::new(state)),
            command,
        )));
        Ok(I::Accepted)
    }
    pub(in crate::game_runtime) fn read_book_page(
        &mut self,
        key: SessionKey,
        id: EntityId,
        book: &WeenieV1,
        index: u32,
    ) -> Result<(), String> {
        if book.weenie_type == 8
            && book.properties.book_pages.len() <= books::PAGE_LIMIT
            && let Some(entry) = book.properties.book_pages.get(index as usize)
        {
            self.private_item_batch(
                key,
                &[P::Book(BookEvent::Page {
                    book: id.0,
                    index,
                    entry: page(entry),
                })],
            )?;
        }
        Ok(())
    }
    pub(in crate::game_runtime) fn read_book(
        &mut self,
        key: SessionKey,
        id: EntityId,
        book: &WeenieV1,
        used: bool,
    ) -> Result<(), String> {
        let mut steps = Vec::new();
        if book.weenie_type != 8 || book.properties.book_pages.len() > books::PAGE_LIMIT {
            return Err("invalid book data".into());
        }
        let pages: Vec<_> = book.properties.book_pages.iter().map(page).collect();
        steps.push(P::Book(open(id, book, &pages)?));
        if used {
            steps.push(P::Simple(SimpleGameEvent::UseDone(0)))
        }
        self.private_item_batch(key, &steps)
    }
    pub(super) fn book_result(
        &mut self,
        key: SessionKey,
        response: Response,
        success: bool,
    ) -> Result<(), String> {
        match response.change {
            Some((kind, index)) => self.private_item_batch(
                key,
                &[P::Book(BookEvent::Changed {
                    book: response.item.0,
                    index,
                    kind,
                    success,
                })],
            ),
            None if !success => self.private_item_batch(
                key,
                &[P::System {
                    text: "Target item cannot be inscribed.",
                    chat_type: 0x05,
                }],
            ),
            // ACE Player_Inventory.HandleActionSetInscription explicitly sends
            // no inscription response. The scribe account remains server-private.
            None => Ok(()),
        }
    }
    pub(super) fn private_item_batch(
        &mut self,
        key: SessionKey,
        steps: &[P<'_>],
    ) -> Result<(), String> {
        if self.network_output.len() >= self.limits.messages {
            return Err("private item output capacity".into());
        }
        let Some((_, binding)) = self.players.entered_bindings().find(|(k, _)| *k == key) else {
            return Ok(());
        };
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("missing item replica")?;
        if replica.key != key || replica.binding != binding {
            return Err("item replica mismatch".into());
        }
        let max = self.limits.message_bytes;
        let batch = replica
            .events
            .project_inventory(
                binding,
                steps,
                &mut replica.item_properties,
                output::object_limits(max),
                output::batch_limits(max),
            )
            .map_err(|e| format!("private item projection: {e:?}"))?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(())
    }
}

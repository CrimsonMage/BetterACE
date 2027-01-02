//! ACE Player_Book.ReadBook/ReadBookPage and Player_Inventory.FindObject
//! (LastUsedHook). Remember only the last authorized source per session slot.
//! Each request still goes through ordinary hidden-hook simulation admission.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mounted {
    pub binding: CharacterBinding,
    pub hook: EntityId,
    pub item: EntityId,
    pub revision: u64,
    pub house: EntityId,
    pub generation: u64,
}

#[derive(Clone, Copy)]
pub(super) struct Read {
    pub mounted: Mounted,
    pub page: Option<u32>,
}

impl Mounted {
    pub(super) fn request(
        self,
        binding: CharacterBinding,
        action: bace_wire::BookAction,
    ) -> Option<Read> {
        use bace_wire::BookAction as A;
        let (book, page) = match action {
            A::BookData { book } => (book, None),
            A::BookPageData { book, page }
                if (page as usize) < bace_inventory::books::PAGE_LIMIT =>
            {
                (book, Some(page))
            }
            _ => return None,
        };
        (self.binding == binding && book == self.item.0).then_some(Read {
            mounted: self,
            page,
        })
    }

    pub(super) fn current(
        self,
        state: &bace_housing::HousingState,
        hook: EntityId,
        item: EntityId,
        revision: u64,
        kind: u32,
    ) -> bool {
        kind == 8
            && state.owner.is_some()
            && !state.hooks_visible
            && state.house == self.house
            && state.generation == self.generation
            && self.hook == hook
            && self.item == item
            && self.revision == revision
    }
}

impl GameRuntime {
    pub(super) fn mounted_read(
        &self,
        key: SessionKey,
        envelope: &GameActionEnvelope<'_>,
    ) -> Result<Option<Read>, String> {
        let Some(mounted) = self.housing.books.get(&key.id) else {
            return Ok(None);
        };
        let Some(binding) = self.players.entered_binding(key) else {
            return Ok(None);
        };
        let request = bace_wire::BookRequest::decode(
            envelope.action,
            envelope.payload,
            self.limits.message_bytes,
            bace_inventory::books::TEXT_LIMIT,
        )
        .map_err(|e| format!("invalid book request: {e:?}"))?;
        let Some(read) = mounted.request(binding, request.action) else {
            return Ok(None);
        };
        if self
            .online_saves
            .inventory_baseline(binding.actor.0, mounted.item.0)
            .is_some()
        {
            return Ok(None);
        }
        Ok(Some(read))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_gameplay_api::SessionId;
    use bace_types::AccountId;
    use bace_wire::BookAction as Action;

    fn mounted() -> Mounted {
        Mounted {
            binding: CharacterBinding {
                actor: EntityId(5),
                account: AccountId(1),
                session: SessionId(9),
            },
            hook: EntityId(0x7000_0123),
            item: EntityId(0x8000_0010),
            revision: 3,
            house: EntityId(0x7000_0122),
            generation: 4,
        }
    }

    #[test]
    fn last_used_hook_matches_only_same_entered_session_and_exact_book() {
        let proof = mounted();
        let viewer = proof.binding;
        let book = proof.item.0;
        let page = Action::BookPageData { book, page: 1 };
        assert_eq!(proof.request(viewer, page.clone()).unwrap().page, Some(1));
        assert!(
            proof
                .request(viewer, Action::BookData { book })
                .unwrap()
                .page
                .is_none()
        );
        for changed in [
            CharacterBinding {
                session: SessionId(10),
                ..viewer
            },
            CharacterBinding {
                actor: EntityId(6),
                ..viewer
            },
            CharacterBinding {
                account: AccountId(2),
                ..viewer
            },
        ] {
            assert!(proof.request(changed, page.clone()).is_none());
        }
        for rejected in [
            Action::BookPageData {
                book: proof.hook.0,
                page: 1,
            },
            Action::BookData { book: book + 1 },
            Action::BookPageData { book, page: 1024 },
            Action::BookAddPage { book },
            Action::BookModifyPage {
                book,
                page: 0,
                text: "overwrite".into(),
            },
            Action::BookDeletePage { book, page: 0 },
            Action::SetInscription {
                object: book,
                text: "overwrite".into(),
            },
        ] {
            assert!(proof.request(viewer, rejected).is_none());
        }
    }

    #[test]
    fn last_used_hook_rejects_replacement_revision_and_access_changes() {
        let proof = mounted();
        let mut home = bace_housing::HousingState {
            house: proof.house,
            owner: Some(EntityId(13)),
            revision: 3,
            generation: proof.generation,
            allegiance_monarch: None,
            purchased_at: 1,
            period_start: 1,
            rent_due: 2,
            interval_seconds: 1,
            maintenance_free: false,
            open: false,
            storage_open: false,
            hooks_visible: false,
            guests: vec![],
            rent: vec![],
        };
        let valid =
            |state: &bace_housing::HousingState| proof.current(state, proof.hook, proof.item, 3, 8);
        assert!(valid(&home));
        assert!(!proof.current(&home, proof.hook, proof.item, 3, 64));
        assert!(!proof.current(&home, proof.hook, proof.item, 4, 8));
        assert!(!proof.current(&home, proof.hook, EntityId(2), 3, 8));
        assert!(!proof.current(&home, EntityId(3), proof.item, 3, 8));
        home.hooks_visible = true;
        assert!(!valid(&home));
        home.hooks_visible = false;
        home.generation += 1;
        assert!(!valid(&home));
    }
}

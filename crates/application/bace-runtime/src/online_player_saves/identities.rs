//! Post-commit lookup is safe only while SQLite permanently pins every
//! durable alias. Rebinding would require keys in the operation receipt.
use super::*;
use bace_db_sqlite::SqliteStore;
use bace_types::EntityId;
use std::{
    ops::Bound,
    pin::Pin,
    task::{Context, Poll, Waker},
};

type Read = Pin<Box<dyn Future<Output = Result<Vec<ObjectIdentity>, String>> + Send>>;
struct Lookup {
    // Transfers between online owners preserve the original acquisition.
    // Removal and reacquisition must invalidate an outstanding lookup.
    requested: Vec<(u32, u64)>,
    read: Read,
}

#[derive(Default)]
pub(super) struct Acquisitions {
    pub(super) serial: u64,
    // One entry per unresolved member of the byte- and count-bounded item set.
    pub(super) pending: BTreeMap<u32, u64>,
    cursor: u32,
    lookup: Option<Lookup>,
    retry_at: Option<Instant>,
}

impl OnlinePlayerSaveService {
    /// Poll at most one indexed bulk read per durability pass. No task per
    /// grant. A failed read leaves the original items and dirty ages intact.
    pub(crate) fn poll_item_identities(&mut self, store: &SqliteStore) -> Result<(), String> {
        let state = &mut self.acquisitions;
        if state.lookup.is_none() {
            if state.pending.is_empty() || state.retry_at.is_some_and(|t| t > Instant::now()) {
                return Ok(());
            }
            let requested: Vec<_> = state
                .pending
                .range((Bound::Excluded(state.cursor), Bound::Unbounded))
                .chain(state.pending.range(..=state.cursor))
                .take(1024)
                .map(|(&id, &serial)| (id, serial))
                .collect();
            state.cursor = requested.last().expect("nonempty pending").0;
            let aliases: Vec<_> = requested.iter().map(|&(id, _)| EntityId(id)).collect();
            let store = store.clone();
            state.lookup = Some(Lookup {
                requested,
                read: Box::pin(async move {
                    store
                        .identities_for_aliases(&aliases)
                        .await
                        .map_err(|error| error.to_string())
                }),
            });
        }
        let lookup = state.lookup.as_mut().expect("started lookup");
        let Poll::Ready(result) = lookup
            .read
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        else {
            return Ok(());
        };
        let requested = state.lookup.take().expect("finished lookup").requested;
        let identities = match result {
            Ok(identities) => identities,
            Err(error) => {
                self.degraded = Some(format!("committed item identity lookup: {error}"));
                state.retry_at = Some(Instant::now() + Duration::from_millis(250));
                return Ok(());
            }
        };
        state.retry_at = None;
        self.accept_item_identities(requested, identities)
    }

    pub(super) fn accept_item_identities(
        &mut self,
        requested: Vec<(u32, u64)>,
        identities: Vec<ObjectIdentity>,
    ) -> Result<(), String> {
        let state = &mut self.acquisitions;
        if identities.len() != requested.len()
            || requested
                .iter()
                .zip(&identities)
                .any(|(&(id, serial), identity)| {
                    id != identity.alias.0
                        || !identity.guid.is_durable()
                        || (state.pending.get(&id) == Some(&serial)
                            && self
                                .items
                                .get(&id)
                                .is_none_or(|item| item.identity.is_some()))
                })
        {
            return Err("committed item identity mismatch".into());
        }
        for ((id, serial), identity) in requested.into_iter().zip(identities) {
            if state.pending.get(&id) == Some(&serial) {
                self.items
                    .get_mut(&id)
                    .expect("verified acquisition")
                    .identity = Some(identity);
                state.pending.remove(&id);
            }
        }
        Ok(())
    }
}

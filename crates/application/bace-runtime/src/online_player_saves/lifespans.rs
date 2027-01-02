//! One deadline per carried timed item. Replacing or retiring a baseline
//! removes its previous deadline, including a rescheduled retry.
use super::*;
use bace_inventory::lifespan::Lifespan;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Deadlines {
    due: BTreeSet<(u64, u32)>,
    indexed: BTreeMap<u32, u64>,
}

impl Deadlines {
    pub(super) fn remove(&mut self, id: u32) {
        if let Some(at) = self.indexed.remove(&id) {
            self.due.remove(&(at, id));
        }
    }
    pub(super) fn update(&mut self, item: &ItemSaveV4) {
        let id = item.entity.object_id;
        self.remove(id);
        if let Some(timer) = Lifespan::from_item(&item.entity.state) {
            self.schedule(id, timer.due_millis());
        }
    }
    fn schedule(&mut self, id: u32, at: u64) {
        self.indexed.insert(id, at);
        self.due.insert((at, id));
    }
}

impl OnlinePlayerSaveService {
    /// Reserve no inventory here. A busy or stale candidate moves behind
    /// other due items until the next heartbeat, with no lost retry.
    pub(crate) fn due_item(&mut self, now: u64) -> Option<(u32, u32)> {
        let &(at, id) = self.lifespans.due.first()?;
        if at > now {
            return None;
        }
        self.lifespans.remove(id);
        let actor = self.items.get(&id)?.owner;
        self.lifespans.schedule(id, now.saturating_add(5000));
        Some((actor, id))
    }
}

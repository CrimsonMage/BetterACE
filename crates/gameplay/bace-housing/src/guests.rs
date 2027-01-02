//! Player_House.HandleAction{AddGuest,RemoveGuest,ModifyStorage} and
//! House.BootAll at ACE 47edade3. Compare the two sides of one committed
//! proposal, so a replayed invitation or a failed payment has no side effects.
use crate::{HousingProposal, HousingReason, HousingState};
use bace_types::EntityId;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestChange {
    Invited,
    InvitedWithStorage,
    StorageGranted,
    StorageRevoked,
    Removed,
}

impl HousingState {
    /// House.HasPermission checks the actual group row. If the monarch owns
    /// the dwelling, their personal owner rights must not pass to members.
    pub fn permits_allegiance(&self, monarch: EntityId, storage: bool) -> bool {
        self.owner.is_some()
            && self.allegiance_monarch == Some(monarch)
            && self
                .guests
                .iter()
                .any(|g| g.player == monarch && (!storage || g.storage))
    }
}

impl HousingProposal {
    /// Only personal grants produce direct notices. The monarchy row represents
    /// a group permission, even when the monarch is an online player.
    pub fn guest_changes(&self) -> BTreeMap<EntityId, GuestChange> {
        let mut changes = BTreeMap::new();
        if self.reason != HousingReason::Permissions || self.before.guests == self.after.guests {
            return changes;
        }
        let mut previous: BTreeMap<_, _> = self
            .before
            .guests
            .iter()
            .map(|g| (g.player, g.storage))
            .collect();
        for guest in &self.after.guests {
            let old = previous.remove(&guest.player);
            if self.after.allegiance_monarch == Some(guest.player) {
                continue;
            }
            let change = match (old, guest.storage) {
                (None, false) => GuestChange::Invited,
                (None, true) => GuestChange::InvitedWithStorage,
                (Some(false), true) => GuestChange::StorageGranted,
                (Some(true), false) => GuestChange::StorageRevoked,
                _ => continue,
            };
            changes.insert(guest.player, change);
        }
        for player in previous.into_keys() {
            if self.before.allegiance_monarch != Some(player) {
                changes.insert(player, GuestChange::Removed);
            }
        }
        changes
    }

    pub fn revoked_entry(&self) -> bool {
        self.reason == HousingReason::Permissions
            && (self.before.open && !self.after.open
                || self.before.allegiance_monarch.is_some()
                    && self.before.allegiance_monarch != self.after.allegiance_monarch
                || self.before.guests.len() > self.after.guests.len())
    }

    /// Explicit guest removal invokes HandleActionBoot even in a public home.
    /// Closing public or allegiance access preserves remaining guest rights.
    /// The simulation additionally excludes roommates and off-property actors.
    pub fn removes_visitor(&self, player: EntityId, monarch: Option<EntityId>) -> bool {
        if !self.revoked_entry() || self.after.owner == Some(player) {
            return false;
        }
        let removed = self.before.allegiance_monarch != Some(player)
            && self.before.guests.iter().any(|g| g.player == player)
            && !self.after.guests.iter().any(|g| g.player == player);
        let closing = self.before.open && !self.after.open
            || self.before.allegiance_monarch.is_some()
                && self.before.allegiance_monarch != self.after.allegiance_monarch;
        removed
            || (closing
                && !self.after.permits(player, false)
                && !monarch.is_some_and(|id| self.after.permits_allegiance(id, false)))
    }
}

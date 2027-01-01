//! Quantity postcondition for player transfers only. Grants, costs and recipe
//! outputs have their own contracts and do not pass through this check.
use super::*;

impl InventoryItem {
    /// ACE Player_Inventory.cs:2243–2403,2849–3042. Validate the signed
    /// request before pickup work and again against the accepted source.
    pub fn transfer_amount(&self, request: InventoryRequest) -> Result<Option<u32>, Error> {
        use InventoryRequest::*;
        let (source, amount, full) = match request {
            Move { .. } | Drop { .. } | Equip { .. } => return Ok(None),
            Merge {
                source,
                target,
                amount,
            } if target != source => (source, amount, true),
            Merge { .. } => return Err(Error::InvalidCount),
            SplitToContainer { item, amount, .. }
            | SplitToWorld { item, amount }
            | SplitToWield { item, amount, .. } => (item, amount, false),
        };
        let amount = u32::try_from(amount).map_err(|_| Error::InvalidCount)?;
        if self.id != source
            || self.is_container
            || amount == 0
            || amount > self.stack
            || !full && amount == self.stack
        {
            return Err(Error::InvalidCount);
        }
        Ok(Some(amount))
    }
}

impl InventoryProposal {
    /// Check the final, placement-adjusted proposal against the original action
    /// and the server's fresh split identity. A matching aggregate count alone
    /// would still allow a debit from a different stack or an oversized split.
    pub fn validate_transfer_quantities(
        &self,
        request: InventoryRequest,
        fresh: Option<EntityId>,
    ) -> Result<(), Error> {
        use InventoryRequest::*;
        let (source, destination, count) = match request {
            Move { item, .. } | Drop { item } | Equip { item, .. } => (item, None, None),
            Merge {
                source,
                target,
                amount,
            } => (source, Some(target), Some(amount)),
            SplitToContainer { item, amount, .. }
            | SplitToWorld { item, amount }
            | SplitToWield { item, amount, .. } => {
                (item, Some(fresh.ok_or(Error::InvalidState)?), Some(amount))
            }
        };
        if fresh.is_some()
            && !matches!(
                request,
                SplitToContainer { .. } | SplitToWorld { .. } | SplitToWield { .. }
            )
            || destination == Some(source)
        {
            return Err(Error::InvalidState);
        }
        let amount = match count {
            Some(value) if value > 0 => value as u32,
            Some(_) => return Err(Error::InvalidCount),
            None => 0,
        };
        // InventoryView admits 4096 rows plus at most one new stack.
        if self.changes.len() > 4097 {
            return Err(Error::Capacity);
        }
        let mut ids = BTreeSet::new();
        let mut debit = None;
        let mut credit = None;
        for change in &self.changes {
            let after = &change.after;
            if !ids.insert(after.id)
                || after.stack > after.maximum_stack
                || (after.stack == 0) != (after.place == ItemPlace::Removed)
            {
                return Err(Error::InvalidState);
            }
            if Some(after.id) == fresh {
                if change.before.is_some() || after.stack != amount || after.is_container {
                    return Err(Error::InvalidState);
                }
                credit = Some(after);
                continue;
            }
            let before = change.before.as_ref().ok_or(Error::InvalidState)?;
            if before.id != after.id
                || before.template != after.template
                || before.attuned != after.attuned
                || before.stack_key != after.stack_key
                || before.place == ItemPlace::Removed
                || before.stack == 0
                || before.stack > before.maximum_stack
            {
                return Err(Error::InvalidState);
            }
            let expected = if after.id == source {
                debit = Some(before);
                if fresh.is_some() && amount >= before.stack {
                    return Err(Error::InvalidCount);
                }
                before.stack.checked_sub(amount)
            } else if Some(after.id) == destination {
                credit = Some(before);
                before.stack.checked_add(amount)
            } else {
                // Slot shifts and ancestor/descendant revisions are permitted.
                Some(before.stack)
            };
            if expected != Some(after.stack) {
                return Err(Error::InvalidCount);
            }
        }
        let debit = debit.ok_or(Error::InvalidState)?;
        if destination.is_some() {
            let credit = credit.ok_or(Error::InvalidState)?;
            if debit.template != credit.template
                || debit.attuned != credit.attuned
                || debit.is_container
                || credit.is_container
                || fresh.is_none()
                    && (debit.stack_key != credit.stack_key
                        || debit.maximum_stack != credit.maximum_stack)
            {
                return Err(Error::InvalidState);
            }
        }
        Ok(())
    }
}

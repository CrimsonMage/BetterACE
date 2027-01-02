//! Book edits, inscriptions and lifespan expiry reserve the item. A move,
//! transfer or logout cannot race the placement receipt.
use super::*;
pub(super) enum Change {
    Write(u32),
    Expire {
        lifespan: bace_inventory::lifespan::Lifespan,
        unix_millis: u64,
    },
}

impl Kernel {
    /// The ordinary equipment path has already checked the worn slot roster,
    /// destination ancestry, busy and combat stance constraints.
    pub(super) fn authorize_expired_dequip(
        &self,
        request: &InventoryPreparedRequest,
        (revision, lifespan, unix_millis): (u64, bace_inventory::lifespan::Lifespan, u64),
    ) -> Result<(), E> {
        let ctx = request.context;
        let actor = ctx.actor;
        let binding = CharacterBinding {
            actor,
            account: ctx.account,
            session: ctx.session,
        };
        let InventoryRequest::Move {
            item, container, ..
        } = request.request
        else {
            return Err(E::InvalidEquip);
        };
        if container != actor || ctx.sequence != 0 || !lifespan.spent(unix_millis) {
            return Err(E::InvalidState);
        }
        if self.characters.entered_binding(actor) != Some(binding)
            || self.world.body(actor).is_err()
        {
            return Err(E::NotBound);
        }
        let row = self.inventory.item(item).ok_or(E::MissingItem)?;
        if row.revision != revision {
            return Err(E::StaleSnapshot);
        }
        if !matches!(row.place,ItemPlace::Contained{container,equipped,..} if container==actor && equipped!=0)
        {
            return Err(E::InvalidEquip);
        }
        if !self.inventory.can_accept() {
            return Err(E::Capacity);
        }
        if self.inventory_commands.trades.trading(actor) || self.player_death_pending(actor) {
            return Err(E::Busy);
        }
        Ok(())
    }

    pub(super) fn reserve_item_write(
        &mut self,
        binding: CharacterBinding,
        item: EntityId,
        revision: u64,
        change: Change,
    ) -> Result<InventoryDecision, E> {
        let actor = binding.actor;
        if self.characters.entered_binding(actor) != Some(binding) {
            return Err(E::NotBound);
        }
        if self.inventory.reserved(actor)
            || self.inventory.reserved(item)
            || self.characters.reserved(actor)
            || self.equipment_mana_pending(actor)
            || self.player_death_pending(actor)
            || self.world.is_in_portal_transit(actor)
            || self.inventory_commands.trades.trading(actor)
        {
            return Err(E::Busy);
        }
        match change {
            Change::Write(sequence) => {
                self.characters
                    .authorize(
                        bace_gameplay_api::ActionContext {
                            account: binding.account,
                            session: binding.session,
                            actor,
                            sequence,
                        },
                        true,
                    )
                    .map_err(|_| E::StaleSequence)?;
            }
            Change::Expire {
                lifespan,
                unix_millis,
            } => {
                if !lifespan.spent(unix_millis) {
                    return Err(E::InvalidState);
                }
                // A wielded item requires an atomic equipment effects patch.
                // Never delete the row behind an active equipment profile.
                self.validate_owned_inventory_path(actor, item)?;
            }
        }
        self.prepare_inventory_time()?;
        let mut items = Vec::new();
        let mut containers = vec![*self.inventory.container(actor).ok_or(E::MissingContainer)?];
        for row in self.inventory.owned_items(actor) {
            if items.len() >= 1023 {
                return Err(E::Capacity);
            }
            items.push(row.clone());
            if row.is_container {
                containers.push(
                    *self
                        .inventory
                        .container(row.id)
                        .ok_or(E::MissingContainer)?,
                )
            }
        }
        let view = bace_inventory::InventoryView {
            items: &items,
            containers: &containers,
        };
        let proposal = match change {
            Change::Write(_) => view.propose_writing(actor, item, revision)?,
            Change::Expire { .. } => {
                let current = self.inventory.item(item).ok_or(E::MissingItem)?;
                if current.revision != revision {
                    return Err(E::StaleSnapshot);
                }
                if current.is_container {
                    return Err(E::InvalidState);
                }
                bace_inventory::propose_take(actor, item, current.stack, view)?
            }
        };
        let operation =
            self.stage_inventory(actor, |inventory| inventory.reserve(actor, proposal))?;
        self.inventory.claim(operation)?;
        self.inventory_commands.writing.insert(operation);
        let ticket = self
            .inventory
            .pending_ticket(operation)
            .expect("just reserved")
            .clone();
        Ok(match change {
            Change::Write(_) => InventoryDecision::Writing(Box::new(ticket)),
            Change::Expire { .. } => InventoryDecision::Expiring(Box::new(ticket)),
        })
    }
}

//! Book edits and inscriptions advance the item's live revision. A move,
//! transfer or logout cannot race the placement receipt.
use super::*;
impl Kernel {
    pub(super) fn reserve_writing(
        &mut self,
        binding: CharacterBinding,
        sequence: u32,
        item: EntityId,
        revision: u64,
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
        let proposal = bace_inventory::InventoryView {
            items: &items,
            containers: &containers,
        }
        .propose_writing(actor, item, revision)?;
        let operation =
            self.stage_inventory(actor, |inventory| inventory.reserve(actor, proposal))?;
        self.inventory.claim(operation)?;
        self.inventory_commands.writing.insert(operation);
        let ticket = self
            .inventory
            .pending_ticket(operation)
            .expect("just reserved")
            .clone();
        Ok(InventoryDecision::Writing(Box::new(ticket)))
    }
}

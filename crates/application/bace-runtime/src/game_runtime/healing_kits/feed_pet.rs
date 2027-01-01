//! A successful Give consumes a unit and changes the same player's registry.
//! Retain the authored message until both have a matching durable receipt.
use super::*;

impl GameRuntime {
    pub(in crate::game_runtime) fn handle_pet_give(
        &mut self,
        key: SessionKey,
        context: ActionContext,
        pet: EntityId,
        item: EntityId,
        amount: u32,
        message: Arc<str>,
    ) -> Result<inventory::InventoryIngress, String> {
        use inventory::InventoryIngress as I;
        if self.healing_kits.has_pending()
            || self.inventory.has_pending()
            || self.crafting.has_pending()
        {
            return Ok(I::Blocked);
        }
        let saved = self
            .online_saves
            .inventory_baseline(context.actor.0, item.0);
        let name = saved
            .and_then(|v| v.entity.state.properties.strings.iter().find(|p| p.id == 1))
            .map_or_else(String::new, |p| p.value.clone());
        let revision = saved.map_or(0, |v| v.entity.mutation_revision);
        let weenie_type = saved.map_or(0, |v| v.entity.state.weenie_type);
        let target_name = self
            .visibility
            .service
            .registered_object_name(pet)
            .unwrap_or_default()
            .to_owned();
        let correlation = self.token()?;
        let phase = if revision == 0
            || name.is_empty()
            || target_name.is_empty()
            || !self.visibility.service.knows(key, pet)
        {
            Phase::Rejected(bace_simulation::HealingKitError::Ownership)
        } else {
            Phase::Ready(Box::new(Some(HealingKitCommand::FeedPet {
                correlation,
                context,
                item,
                item_revision: revision,
                pet,
                amount,
            })))
        };
        self.healing_kits.pending = Some(Pending {
            key,
            context,
            item,
            name,
            target_name,
            healer_name: String::new(),
            patient: None,
            patient_delivered: false,
            lock_incarnation: None,
            weenie_type,
            vital: None,
            food: None,
            scroll: None,
            pet_give: Some(message),
            reward: None,
            revision,
            target: pet,
            correlation,
            motion: None,
            return_style: None,
            phase,
            ticket: None,
            completion: None,
        });
        self.healing_kits.failures.remove(&key);
        Ok(I::Accepted)
    }
}

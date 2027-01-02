//! Timed and character-bound item ingress.
use super::*;

impl GameRuntime {
    pub(super) fn item_denial(
        &self,
        state: &bace_content::WeenieV1,
        actor: EntityId,
        property: u32,
    ) -> Option<bace_wire::WeenieError> {
        if state
            .properties
            .instance_ids
            .iter()
            .any(|p| p.id == property && p.value != 0 && p.value != actor.0)
        {
            return Some(bace_wire::WeenieError::YouDoNotOwnThatItem);
        }
        let timer = bace_inventory::lifespan::Lifespan::from_item(state)?;
        let now = self
            .clock
            .unix_millis
            .saturating_add(self.last_elapsed.as_millis() as u64);
        timer.spent(now).then_some(bace_wire::WeenieError::BadParam)
    }

    // Check before Use fans out to the different activity owners.
    // Simulation independently enforces equipment and activation policies.
    pub(in crate::game_runtime) fn check_owned_action(
        &mut self,
        key: SessionKey,
        message: &ReceivedMessage,
    ) -> Result<InventoryIngress, String> {
        use bace_wire::opcode::GameActionType as Op;
        let Ok(envelope) =
            bace_wire::GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
        else {
            return Ok(InventoryIngress::Unsupported);
        };
        let (property, activation) = match envelope.action {
            Op::Use | Op::UseWithTarget => (31, true),
            Op::GetAndWieldItem | Op::StackableSplitToWield => (38, false),
            _ => return Ok(InventoryIngress::Unsupported),
        };
        let Some(binding) = self.players.entered_binding(key) else {
            return Ok(InventoryIngress::Unsupported);
        };
        // All four layouts start with a source ID. Never resolve an arbitrary
        // world ID or another character's inventory here.
        let Some(bytes) = envelope.payload.first_chunk::<4>() else {
            return Ok(InventoryIngress::Unsupported);
        };
        let item = EntityId(u32::from_le_bytes(*bytes));
        let Some(row) = self
            .online_saves
            .inventory_baseline(binding.actor.0, item.0)
        else {
            return Ok(InventoryIngress::Unsupported);
        };
        let Some(error) = self.item_denial(&row.entity.state, binding.actor, property) else {
            return Ok(InventoryIngress::Unsupported);
        };
        if self.network_output.len() >= self.limits.messages {
            return Ok(InventoryIngress::Blocked);
        }
        let code = error.value();
        if activation {
            self.private_item_batch(
                key,
                &[bace_replication::InventoryProjection::Simple(
                    bace_wire::SimpleGameEvent::UseDone(code),
                )],
            )?;
        } else {
            self.project_inventory_rejection(
                key,
                binding,
                item,
                code,
                "restricted or expired item",
            )?;
        }
        Ok(InventoryIngress::Accepted)
    }
}

//! ACE PickUp / Wield / UnWield direct broadcasts. Only the durable owner
//! receives the text and replaying a blocked projection reuses the same draw.
use super::*;
use bace_replication::ReplicationMessage;
use bace_wire::{ChatMessage, ChatMessageType};

fn category(before: Option<ItemPlace>, after: ItemPlace, external: bool) -> Option<u32> {
    let ItemPlace::Contained { equipped: new, .. } = after else {
        return None;
    };
    match before {
        Some(ItemPlace::Contained { equipped: 0, .. }) | None if new != 0 => Some(25),
        Some(ItemPlace::Contained { equipped, .. }) if equipped != 0 && new == 0 => Some(26),
        Some(ItemPlace::World) if new == 0 => Some(10),
        Some(ItemPlace::World) if external => Some(25),
        Some(ItemPlace::Contained { .. }) if external && new == 0 => Some(10),
        _ => None,
    }
}

impl GameRuntime {
    pub(in crate::game_runtime::inventory) fn item_transition_draw(
        &self,
        operation: u64,
        item: EntityId,
        category: u32,
    ) -> Result<f64, String> {
        let mut identity = [0u8; 16];
        identity[..8].copy_from_slice(&self.bootstrap.world_owner.epoch().to_le_bytes());
        identity[8..].copy_from_slice(&operation.to_le_bytes());
        let draw = self
            .bootstrap
            .random
            .root()
            .event_stream(identity, bace_random::Domain::Npc)
            .and_then(|r| {
                r.fork(
                    b"item-transition",
                    u64::from(item.0) << 32 | u64::from(category),
                )
            })
            .and_then(|mut r| r.next_u64())
            .map_err(|e| format!("item emote stream: {e:?}"))?;
        Ok((draw >> 11) as f64 / (1_u64 << 53) as f64)
    }

    pub(in crate::game_runtime::inventory) fn committed_item_broadcasts(
        &self,
        completion: &InventoryCompletion,
        item: EntityId,
        limits: &mut BatchLimits,
        after_wield: bool,
    ) -> Result<Vec<ReplicationMessage>, String> {
        let operation = &completion.work.operation;
        if !completion.committed
            || !matches!(
                operation.request,
                InventoryRequest::Move { .. }
                    | InventoryRequest::Equip { .. }
                    | InventoryRequest::SplitToWield { .. }
            )
        {
            return Ok(Vec::new());
        }
        let Some(change) = operation
            .ticket
            .proposal
            .changes
            .iter()
            .find(|c| c.after.id == item)
        else {
            return Ok(Vec::new());
        };
        let Some(saved) = self
            .online_saves
            .inventory_baseline(operation.binding.actor.0, item.0)
            .filter(|row| {
                row.entity.mutation_revision == change.after.revision
                    && row.entity.state.weenie_id == change.after.template
            })
        else {
            return Ok(Vec::new());
        };
        let source = &saved.entity.state;
        if source.properties.emotes.is_empty() {
            return Ok(Vec::new());
        }
        let before = change.before.as_ref().map(|b| b.place);
        let external = completion
            .work
            .external
            .iter()
            .any(|s| s.entity.object_id == item.0);
        let selected = category(before, change.after.place, external);
        let selected = if after_wield {
            (selected == Some(25) && before == Some(ItemPlace::World)).then_some(10)
        } else {
            selected
        };
        let Some(category) = selected else {
            return Ok(Vec::new());
        };
        self.item_broadcasts(operation, item, source, category, limits)
    }

    pub(in crate::game_runtime::inventory) fn item_broadcasts(
        &self,
        operation: &bace_simulation::InventoryOperation,
        item: EntityId,
        source: &bace_content::WeenieV1,
        category: u32,
        limits: &mut BatchLimits,
    ) -> Result<Vec<ReplicationMessage>, String> {
        let draw = self.item_transition_draw(operation.ticket.operation, item, category)?;
        let mut result = Vec::new();
        let branch = operation
            .item_scripts
            .iter()
            .find(|(id, script)| *id == item && script.trigger() as u32 == category)
            .and_then(|(_, script)| script.direct());
        let broadcasts = bace_emotes::NativeProgram::immediate_broadcasts(source, category, draw)
            .iter()
            .map(|a| a.message.as_deref().ok_or("missing item broadcast"));
        for text in broadcasts.chain(branch.map(Ok)) {
            let bytes = ChatMessage::System {
                text: text?,
                chat_type: ChatMessageType::Broadcast as u32,
            }
            .encode()
            .map_err(|e| e.to_string())?;
            if bytes.len() > limits.max_message_bytes {
                return Err("item broadcast size".into());
            }
            limits.max_messages = limits
                .max_messages
                .checked_sub(1)
                .ok_or("item broadcast count")?;
            limits.max_bytes = limits
                .max_bytes
                .checked_sub(bytes.len())
                .ok_or("item broadcast budget")?;
            result.push(ReplicationMessage { queue: 9, bytes });
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::{Emote, EmoteAction, WeenieV1};
    #[test]
    fn item_emotes_exclude_slot_moves_and_never_partially_run_scripts() {
        let carried = |equipped| ItemPlace::Contained {
            container: EntityId(1),
            slot: 0,
            equipped,
        };
        assert_eq!(category(Some(carried(0)), carried(0), true), Some(10));
        assert_eq!(category(Some(carried(0)), carried(0), false), None);
        assert_eq!(
            category(Some(ItemPlace::World), carried(0), false),
            Some(10)
        );
        assert_eq!(category(Some(ItemPlace::World), carried(1), true), Some(25));
        assert_eq!(category(Some(ItemPlace::World), carried(1), false), None);
        assert_eq!(category(Some(carried(0)), carried(1), false), Some(25));
        assert_eq!(category(Some(carried(1)), carried(2), false), None);
        assert_eq!(category(Some(carried(1)), carried(0), false), Some(26));
        assert_eq!(category(None, carried(0), false), None);
        assert_eq!(category(None, carried(1), false), Some(25));
        let mut source = WeenieV1 {
            schema_version: 1,
            weenie_id: 21373,
            class_name: "mask".into(),
            weenie_type: 2,
            last_modified: None,
            properties: Default::default(),
        };
        let set = |probability, text: &str| Emote {
            category: 25,
            probability,
            actions: vec![EmoteAction {
                r#type: 18,
                message: Some(text.into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        source.properties.emotes = vec![set(0.5, "b"), set(0.25, "a")];
        let select = |w: &WeenieV1, draw| {
            bace_emotes::NativeProgram::immediate_broadcasts(w, 25, draw)
                .first()
                .and_then(|a| a.message.clone())
        };
        assert_eq!(select(&source, 0.24).as_deref(), Some("a"));
        assert_eq!(select(&source, 0.25).as_deref(), Some("b"));
        assert_eq!(select(&source, 0.50), None);
        source.properties.emotes[1].actions.push(EmoteAction {
            r#type: 22,
            ..Default::default()
        });
        assert_eq!(select(&source, 0.), None);
    }
}

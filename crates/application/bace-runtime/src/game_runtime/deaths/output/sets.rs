//! Player_Inventory.cs:396–415 sends the private spell-set transitions
//! between the Unwield sound and DeleteObject. Never include observer indices.
use super::*;
use bace_simulation::{DeathSetEffect, PlayerDeathTicket};
use bace_wire::MagicEvent;

pub(super) enum SetMessage {
    Remove { spell: u16, layer: u16 },
    Update(bace_wire::Enchantment),
}

pub(super) fn append<'a>(
    steps: &mut Vec<P<'a>>,
    item: EntityId,
    messages: &'a [(EntityId, SetMessage)],
) {
    for (_, message) in messages.iter().filter(|(id, _)| *id == item) {
        steps.push(P::Magic(match message {
            SetMessage::Remove { spell, layer } => MagicEvent::Dispel {
                spell: *spell,
                layer: *layer,
            },
            SetMessage::Update(entry) => MagicEvent::UpdateEnchantment(entry),
        }));
    }
}

impl GameRuntime {
    pub(super) fn death_set_messages(
        &self,
        key: SessionKey,
        ticket: &PlayerDeathTicket,
    ) -> Result<Vec<(EntityId, SetMessage)>, String> {
        let mut messages = Vec::with_capacity(ticket.set_effects.len());
        for (item, event) in &ticket.set_effects {
            let message = match event {
                DeathSetEffect::Remove { spell, layer } => SetMessage::Remove {
                    spell: u16::try_from(*spell).map_err(|_| "death set spell overflow")?,
                    layer: *layer,
                },
                DeathSetEffect::Update(entry) => {
                    let table = self
                        .sessions
                        .get(&key)
                        .and_then(|session| session.loading.as_ref())
                        .and_then(|loading| loading.spell_table.as_ref())
                        .ok_or("death set spell table missing")?;
                    let definition = crate::player_assets::player_enchantment_definition(
                        entry.spell,
                        table,
                        &self.assets.spell_rows,
                    )
                    .ok_or("death set spell definition missing")?;
                    let projection = crate::enchantment_saves::prepare_enchantment_projection(
                        entry,
                        Some(definition),
                    )
                    .map_err(|e| format!("death set projection: {e}"))?;
                    let registry = bace_replication::project_enchantments(&[projection], 1)
                        .map_err(|e| format!("death set wire: {e:?}"))?;
                    let wire = registry
                        .additive
                        .into_iter()
                        .chain(registry.multiplicative)
                        .chain(registry.cooldown)
                        .next()
                        .ok_or("death set spell absent")?;
                    SetMessage::Update(wire)
                }
            };
            messages.push((*item, message));
        }
        Ok(messages)
    }
}

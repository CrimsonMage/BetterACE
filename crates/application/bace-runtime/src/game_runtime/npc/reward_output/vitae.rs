//! ACE Player_Death.InflictVitaePenalty and EnchantmentManager.Remove.
//! Registry vitae layer 1 is always displayed on client layer 0.
use super::*;
use bace_simulation::NpcVitaeTicket;

pub(super) fn project(
    session: Option<&crate::game_runtime::Session>,
    assets: &crate::game_runtime::GameRuntimeAssets,
    ticket: &NpcVitaeTicket,
) -> Result<Option<bace_wire::Enchantment>, String> {
    let Some(entry) = ticket.registry.entry() else {
        return Ok(None);
    };
    let table = session
        .and_then(|session| session.loading.as_ref())
        .and_then(|loading| loading.spell_table.as_ref())
        .ok_or("NPC vitae spell table missing")?;
    let definition =
        crate::player_assets::player_enchantment_definition(entry.spell, table, &assets.spell_rows);
    let projection = crate::enchantment_saves::prepare_enchantment_projection(entry, definition)
        .map_err(|e| format!("NPC vitae projection {e}"))?;
    Ok(bace_replication::project_enchantments(&[projection], 1)
        .map_err(|e| format!("NPC vitae wire {e:?}"))?
        .vitae)
}

pub(super) fn append<'a>(
    ticket: &NpcVitaeTicket,
    entry: Option<&'a bace_wire::Enchantment>,
    steps: &mut Vec<P<'a>>,
) -> Result<(), String> {
    match (ticket.penalty_level, entry) {
        (Some(level), Some(entry)) => {
            steps.push(P::PrivateProperty {
                property: 139,
                value: bace_wire::PropertyValue::Int(level as i32),
            });
            steps.push(P::PrivateProperty {
                property: 129,
                value: bace_wire::PropertyValue::Int(0),
            });
            steps.push(P::Magic(bace_wire::MagicEvent::UpdateEnchantment(entry)));
        }
        (None, None) => {
            steps.push(P::Magic(bace_wire::MagicEvent::Remove {
                spell: 666,
                layer: 0,
            }));
            steps.push(P::Effect(bace_wire::CombatEffect::Sound {
                object_id: ticket.actor.0,
                sound_id: 0x96,
                volume: 1.,
            }));
        }
        _ => return Err("NPC vitae wire mismatch".into()),
    }
    Ok(())
}

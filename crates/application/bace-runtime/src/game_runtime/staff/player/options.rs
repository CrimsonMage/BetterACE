//! ACE HandleConfig refreshes PlayerDescription after applying the option.
//! Rebuild it from a fresh owner read, never from the login snapshot.
use super::*;
impl GameRuntime {
    pub(in crate::game_runtime::staff) fn refresh_player_options(
        &mut self,
        pending: &Pending,
        snapshot: &bace_simulation::PlayerReadSnapshot,
        unix: u64,
    ) -> Result<(), String> {
        let key = pending.key;
        let binding = snapshot.binding();
        let Some(session) = self
            .sessions
            .get(&key)
            .filter(|s| !s.disconnected && !s.terminated)
        else {
            return Ok(());
        };
        let loading = session.loading.as_ref().ok_or("config loading missing")?;
        let (baseline, _, _) = self
            .online_saves
            .baseline(binding.actor.0)
            .ok_or("config player baseline missing")?;
        let saved = crate::player_saves::freeze_player_snapshot(baseline, snapshot, unix)
            .map_err(|e| e.to_string())?;
        let sources = self.online_saves.captured_inventory_baselines(snapshot)?;
        let items = sources
            .iter()
            .map(|i| {
                Ok(crate::player_entry::EntryInventoryItem {
                    entity: &i.entity,
                    placement: i
                        .placement
                        .as_ref()
                        .ok_or("config item placement missing")?,
                })
            })
            .collect::<Result<Vec<_>, &'static str>>()?;
        let spell_table = loading
            .spell_table
            .as_ref()
            .ok_or("config spell table missing")?;
        let enchantments = snapshot
            .enchantments()
            .ok_or("config enchantments missing")?
            .entries()
            .iter()
            .map(|entry| {
                crate::enchantment_saves::prepare_enchantment_projection(
                    entry,
                    crate::player_assets::player_enchantment_definition(
                        entry.spell,
                        spell_table,
                        &self.assets.spell_rows,
                    ),
                )
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let plussed = loading.loaded.is_plussed
            || (self.assets.policy.override_character_permissions
                && session.account.access_level as u8 > 1);
        let description = crate::player_entry::prepare_player_description(
            &saved,
            &items,
            &enchantments,
            plussed,
        )?;
        let replica = self
            .players
            .replication(binding.actor)
            .filter(|r| r.binding == binding && r.key == key)
            .ok_or("config recipient changed")?;
        let batch = replica
            .events
            .project_player_description(
                binding,
                &description,
                crate::game_runtime::entry::entry_limits(self.limits.message_bytes),
            )
            .map_err(|e| format!("config description: {e:?}"))?;
        self.staff.output.push_back(
            crate::game_messages::session_batch_command(key, batch).map_err(|e| e.to_string())?,
        );
        Ok(())
    }
}

//! Adapt the accepted world event catalog once, before simulation starts.
//! Both NPC emotes and generator checks use the same Events instance.
use super::Kernel;
use bace_gameplay_api::NpcFailure;
use bace_world_events::{EventDefinition, EventState, Events};

impl Kernel {
    pub fn configure_npc_services_with_catalogs(
        &mut self,
        root: std::sync::Arc<bace_random::RandomRoot>,
        unix_seconds: u32,
        quests: Vec<(String, bace_quests::QuestDefinition)>,
        events: Vec<bace_content::EventRowV1>,
        pk_world: bool,
    ) -> Result<(), NpcFailure> {
        if events.len() > 65_536 {
            return Err(NpcFailure::MissingContent);
        }
        let definitions = events
            .into_iter()
            .map(|row| {
                // ACE.Entity/Enum/GameEventState.cs at the official pin.
                let state = match row.state {
                    0 => EventState::Undefined,
                    1 => EventState::Enabled,
                    2 => EventState::Disabled,
                    3 => EventState::Off,
                    4 => EventState::On,
                    _ => return Err(NpcFailure::MissingContent),
                };
                Ok(EventDefinition {
                    name: row.name,
                    start: row.start_time,
                    end: row.end_time,
                    state,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let events =
            Events::prepare(definitions, pk_world).map_err(|_| NpcFailure::MissingContent)?;
        self.configure_npc_services(root, unix_seconds, quests, events)
    }
}

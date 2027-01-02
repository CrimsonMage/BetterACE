//! Pinned ACE 47edade3 ContractManager refreshes a player's own list when a
//! tracked quest changes. Retain DAT names for full-list rejections, flags and timers.
use bace_quests::{ContractFlags, QuestDefinition, QuestProgress, quest_key};
use bace_storage_codec::PlayerSaveV6;
use bace_wire::{ContractEvent, ContractTracker};
use std::collections::BTreeMap;

#[derive(Default, Debug)]
pub struct ContractCatalog {
    rows: BTreeMap<u32, (u32, ContractFlags, String)>,
    timers: BTreeMap<String, QuestDefinition>,
}

pub(super) enum Update {
    Membership {
        id: u32,
        delete: bool,
        display: bool,
    },
    Quest(String),
}

impl ContractCatalog {
    pub(crate) fn prepare(
        contracts: &BTreeMap<u32, bace_dat::Contract>,
        quests: &[(String, QuestDefinition)],
    ) -> Result<Self, String> {
        let mut result = Self::default();
        let mut timers = std::collections::BTreeSet::new();
        let normalize = |name: &str| {
            if name.trim().is_empty() {
                Ok(String::new())
            } else {
                quest_key(name).map_err(|_| "invalid DAT contract flag")
            }
        };
        for (&id, c) in contracts {
            let flags = ContractFlags {
                started: normalize(&c.started_quest)?,
                stamped: normalize(&c.stamped_quest)?,
                progress: normalize(&c.progress_quest)?,
                timer: normalize(&c.timer_quest)?,
                finished: normalize(&c.finished_quest)?,
                repeat: normalize(&c.repeat_time_quest)?,
            };
            for name in [&flags.timer, &flags.repeat] {
                if !name.is_empty() {
                    timers.insert(name.clone());
                }
            }
            result.rows.insert(id, (c.version, flags, c.name.clone()));
        }
        for (name, definition) in quests {
            let key = quest_key(name).map_err(|_| "invalid quest key in startup index")?;
            if timers.contains(&key) {
                result.timers.insert(key, *definition);
            }
        }
        Ok(result)
    }

    pub(super) fn name(&self, id: u32) -> Option<&str> {
        self.rows.get(&id).map(|(_, _, name)| name.as_str())
    }

    fn tracker(
        &self,
        id: u32,
        registry: &BTreeMap<String, QuestProgress>,
        now: u32,
    ) -> Result<ContractTracker, String> {
        let (version, flags, _) = self
            .rows
            .get(&id)
            .ok_or_else(|| format!("missing contract DAT row {id}"))?;
        let status = flags
            .evaluate(
                now,
                1.,
                |key| registry.get(key).copied(),
                |key| self.timers.get(key).copied(),
            )
            .map_err(|e| format!("contract {id} timer: {e:?}"))?;
        Ok(ContractTracker {
            version: *version,
            id,
            stage: status.stage,
            time_when_done: status.time_when_done,
            time_when_repeats: status.time_when_repeats,
        })
    }

    pub(super) fn login(
        &self,
        player: &PlayerSaveV6,
        now: u32,
    ) -> Result<Vec<ContractTracker>, String> {
        if player.contracts.is_empty() {
            return Ok(vec![]);
        }
        let quests = progress(player)?;
        player
            .contracts
            .iter()
            .map(|row| self.tracker(row.id, &quests, now))
            .collect()
    }

    pub(super) fn updates(
        &self,
        player: &PlayerSaveV6,
        update: &Update,
        now: u32,
    ) -> Result<Vec<ContractEvent<'static>>, String> {
        let mut entries = Vec::new();
        match update {
            Update::Membership {
                id,
                delete,
                display,
            } => entries.push((*id, *delete, *display)),
            Update::Quest(name) => {
                let key = quest_key(name).map_err(|_| "invalid monitored quest name")?;
                for row in &player.contracts {
                    if self
                        .rows
                        .get(&row.id)
                        .is_some_and(|(_, flags, _)| flags.monitors(&key))
                    {
                        entries.push((row.id, false, row.display));
                    }
                }
            }
        }
        if entries.is_empty() {
            return Ok(vec![]);
        }
        let quests = progress(player)?;
        entries
            .into_iter()
            .map(|(id, delete, display)| {
                Ok(ContractEvent::Update {
                    tracker: self.tracker(id, &quests, now)?,
                    delete,
                    display,
                })
            })
            .collect()
    }
}

fn progress(player: &PlayerSaveV6) -> Result<BTreeMap<String, QuestProgress>, String> {
    let mut lookup = BTreeMap::new();
    for quest in &player.player.quests {
        let key = quest_key(&quest.name).map_err(|_| "invalid tracked quest key")?;
        let progress = QuestProgress {
            last_completed_seconds: u32::try_from(quest.last_completed)
                .map_err(|_| "invalid tracked quest time")?,
            completions: quest.completions as i32,
        };
        if lookup.insert(key, progress).is_some() {
            return Err("duplicate tracked quest".into());
        }
    }
    Ok(lookup)
}

pub(super) fn now(clock: super::GameClock, elapsed: std::time::Duration) -> Result<u32, String> {
    let millis = u128::from(clock.unix_millis) + elapsed.as_millis();
    u32::try_from(millis / 1000).map_err(|_| "contract clock overflow".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_storage_codec::{ContractSaveV1, EntitySaveV1, PlayerSaveV1, QuestSaveV1};

    #[test]
    fn regrant_and_login_read_current_quest_state_and_unrelated_stamps_are_silent() {
        let mut player = PlayerSaveV6::migrate_v1(PlayerSaveV1 {
            entity: EntitySaveV1 {
                object_id: 0x50000001,
                template_revision: 1,
                mutation_revision: 1,
                state: bace_content::WeenieV1 {
                    schema_version: 1,
                    weenie_id: 1,
                    class_name: "human".into(),
                    weenie_type: 1,
                    last_modified: None,
                    properties: Default::default(),
                },
            },
            account_id: 1,
            name: "Alice".into(),
            metadata: Default::default(),
            quests: vec![QuestSaveV1 {
                name: "LifestoneFound1111".into(),
                last_completed: 10,
                completions: 1,
            }],
        })
        .unwrap();
        let mut catalog = ContractCatalog::default();
        catalog.rows.insert(
            185,
            (
                0,
                ContractFlags {
                    started: "LIFESTONEFOUND1111".into(),
                    finished: "BARTENDERFOUND1111".into(),
                    ..Default::default()
                },
                "Lifestone".into(),
            ),
        );
        let row = ContractSaveV1 {
            id: 185,
            display: false,
        };
        player.contracts.push(row);
        let initial = catalog.login(&player, 100).unwrap();
        assert_eq!(initial[0].stage, 2);
        assert!(
            catalog
                .updates(&player, &Update::Quest("other".into()), 100)
                .unwrap()
                .is_empty()
        );
        player.contracts.clear();
        player.player.quests.push(QuestSaveV1 {
            name: "BartenderFound1111".into(),
            last_completed: 101,
            completions: 1,
        });
        let quest = Update::Quest("bartenderfound1111".into());
        assert!(catalog.updates(&player, &quest, 102).unwrap().is_empty());
        player.contracts.push(row);
        let add = Update::Membership {
            id: 185,
            delete: false,
            display: false,
        };
        let updated = catalog.updates(&player, &add, 103).unwrap();
        assert_eq!(catalog.updates(&player, &quest, 103).unwrap(), updated);
        let tracker = catalog.login(&player, 103).unwrap()[0];
        assert_eq!(tracker.stage, 3);
        assert_eq!(
            updated,
            [ContractEvent::Update {
                tracker,
                delete: false,
                display: false
            }]
        );
    }
}

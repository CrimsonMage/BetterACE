//! Include live chest timers in the existing frozen quest rows. The routine
//! and final snapshots share this overlay with the inventory transaction that
//! can first make generated loot durable.
use bace_quests::{QuestProgress, quest_key};
use bace_storage_codec::{QuestSaveV1, SaveCodecError};
use std::{collections::BTreeMap, sync::Arc};

pub(super) fn overlay(
    rows: &mut Vec<QuestSaveV1>,
    stamps: &[(Arc<str>, QuestProgress)],
) -> Result<(), SaveCodecError> {
    if stamps.is_empty() {
        return Ok(());
    }
    let mut changes: BTreeMap<&str, _> = stamps.iter().map(|(k, v)| (k.as_ref(), *v)).collect();
    for row in rows.iter_mut() {
        let key = quest_key(&row.name).map_err(|_| SaveCodecError::Invalid("saved chest quest"))?;
        if let Some(value) = changes.remove(key.as_str()) {
            row.last_completed = i64::from(value.last_completed_seconds);
            row.completions = value.completions as u32;
        }
    }
    rows.extend(changes.into_iter().map(|(key, value)| QuestSaveV1 {
        name: key.to_owned(),
        last_completed: i64::from(value.last_completed_seconds),
        completions: value.completions as u32,
    }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chest_quest_save_preserves_unrelated_names_and_does_not_duplicate_on_recapture() {
        let other = QuestSaveV1 {
            name: "EarlierFlag".into(),
            completions: 7,
            last_completed: 654,
        };
        let mut rows = vec![
            other.clone(),
            QuestSaveV1 {
                name: "LootFieldSupplies".into(),
                completions: 1,
                last_completed: 1,
            },
        ];
        let stamps = [
            (
                Arc::from("LOOTFIELDSUPPLIES"),
                QuestProgress {
                    completions: 2,
                    last_completed_seconds: 518401,
                },
            ),
            (
                Arc::from("KEEPSUPPLYWAIT"),
                QuestProgress {
                    completions: 1,
                    last_completed_seconds: 518415,
                },
            ),
        ];
        overlay(&mut rows, &stamps).unwrap();
        let saved = rows.clone();
        overlay(&mut rows, &stamps).unwrap();
        assert_eq!(rows, saved);
        assert_eq!(
            rows,
            [
                other,
                QuestSaveV1 {
                    name: "LootFieldSupplies".into(),
                    completions: 2,
                    last_completed: 518401
                },
                QuestSaveV1 {
                    name: "KEEPSUPPLYWAIT".into(),
                    completions: 1,
                    last_completed: 518415
                }
            ]
        );
    }
}

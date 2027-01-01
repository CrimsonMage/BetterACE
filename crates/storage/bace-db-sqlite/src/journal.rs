//! Backend selection for a freshly connected store. SQLite retains content
//! and host metadata. A journal error must never fall back to SQL players.
use crate::{SqliteStore, StoreError};
use bace_db_journal::{
    Error, Limits,
    game::{GameDatabase, GameHandle},
};

impl From<Error> for StoreError {
    fn from(e: Error) -> Self {
        match e {
            Error::Invalid(m) => Self::Invalid(m),
            Error::Uncertain(e) => Self::CommitUncertain(sqlx::Error::Io(e)),
            Error::OwnershipConflict => Self::OwnershipConflict,
            Error::OperationMismatch => Self::OperationMismatch,
            Error::NameConflict => Self::NameConflict,
            Error::CharacterSlotsFull => Self::CharacterSlotsFull,
            Error::Conflict(id) => Self::Conflict(id),
            e => Self::Journal(e),
        }
    }
}
impl SqliteStore {
    pub async fn with_player_journal(mut self) -> Result<Self, StoreError> {
        let mut path = self
            .pool
            .connect_options()
            .get_filename()
            .canonicalize()?
            .into_os_string();
        path.push(".players");
        self.game = Some(
            tokio::task::spawn_blocking(move || {
                let root = std::path::PathBuf::from(path);
                let limits = Limits::default();
                // Leave a durable sibling witness. Losing the entire directory
                // must never turn an existing shard into a fresh empty world.
                let mut marker = root.as_os_str().to_owned();
                marker.push(".required");
                let marker = std::path::PathBuf::from(marker);
                let required = marker.try_exists()?;
                let db = if required || root.try_exists()? {
                    GameDatabase::open(&root, limits)?
                } else {
                    GameDatabase::create(&root, limits)?
                };
                if !required {
                    std::fs::File::create_new(marker)?.sync_all()?;
                    #[cfg(unix)]
                    std::fs::File::open(root.parent().ok_or(Error::Invalid("journal parent"))?)?
                        .sync_all()?;
                }
                Ok::<_, Error>(db)
            })
            .await
            .map_err(|_| StoreError::Invalid("journal open worker"))?
            .map(GameHandle::new)?,
        );
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_persistence::{OfflineXpEvent, OwnershipState, SaveSnapshot};
    use std::time::Duration;

    #[tokio::test]
    async fn journal_plays_without_a_sql_connection_and_rejects_missing_or_duplicate_storage() {
        let d = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", d.path().join("content.db").display());
        let connect = || async {
            SqliteStore::connect(&url, 1)
                .await
                .unwrap()
                .with_player_journal()
                .await
        };
        let db = connect().await.unwrap();
        db.migrate().await.unwrap();
        assert!(connect().await.is_err());
        let mut owner = db.acquire_world_owner().await.unwrap();
        assert_eq!(owner.recover_characters().await.unwrap(), 0);
        // A fallback to any SQLite player table now fails.
        db.pool.close().await;
        let reserved = db.reserved_writer(Duration::from_secs(1)).await.unwrap();
        let mut save = SaveSnapshot {
            object_id: 101,
            mutation_revision: 1,
            expected_version: 0,
            bytes: vec![1],
        };
        let offline = db.create_owned_character(&save).await.unwrap();
        let credit = OfflineXpEvent {
            event_id: "credit".into(),
            source_character: 102,
            target_character: 101,
            amount: 123,
        };
        db.enqueue_xp_event(&credit).await.unwrap();
        assert_eq!(db.pending_xp_events(101, 1).await.unwrap(), [credit]);
        assert!(
            db.apply_offline_xp("credit", offline)
                .await
                .unwrap()
                .newly_applied
        );
        assert!(
            !db.apply_offline_xp("credit", offline)
                .await
                .unwrap()
                .newly_applied
        );
        let loading = db.begin_login(offline).await.unwrap();
        assert_eq!(loading.cached_xp, 123);
        let online = db.finish_login(loading.lease).await.unwrap();
        save.expected_version = 1;
        save.mutation_revision = 2;
        save.bytes = vec![2];
        reserved.save_owned(online, &save).await.unwrap();
        reserved.close().await;
        owner.check().await.unwrap();
        db.drain_player_journal().await.unwrap();
        owner.close().await.unwrap();
        let db = connect().await.unwrap();
        let mut owner = db.acquire_world_owner().await.unwrap();
        assert_eq!(owner.recover_characters().await.unwrap(), 1);
        assert_eq!(
            db.character_lease(101).await.unwrap().unwrap().state,
            OwnershipState::Offline
        );
        assert!(db.begin_logout(online).await.is_err());
        assert_eq!(db.load(101).await.unwrap().unwrap().bytes, [2]);
        for table in [
            "character_ownership",
            "entity_snapshots",
            "offline_xp_events",
            "object_guids",
        ] {
            let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
                .fetch_one(&db.pool)
                .await
                .unwrap();
            assert_eq!(count, 0);
        }
        owner.close().await.unwrap();
        db.close().await;
        std::fs::rename(
            d.path().join("content.db.players"),
            d.path().join("detached"),
        )
        .unwrap();
        assert!(connect().await.is_err());
        assert!(!d.path().join("content.db.players").exists());
    }
}

pub struct Fixture<const NATIVE: bool> {
    directory: tempfile::TempDir,
}
impl<const NATIVE: bool> Fixture<NATIVE> {
    pub fn native(&self) -> bool {
        NATIVE
    }
    pub fn start() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
        }
    }
    pub fn url(&self) -> String {
        format!(
            "sqlite://{}/betterace.sqlite3",
            self.directory.path().display()
        )
    }

    pub async fn connect(
        &self,
        n: u32,
    ) -> Result<bace_db_sqlite::SqliteStore, bace_db_sqlite::StoreError> {
        let db = bace_db_sqlite::SqliteStore::connect(&self.url(), n).await?;
        if NATIVE {
            db.with_player_journal().await
        } else {
            Ok(db)
        }
    }
}

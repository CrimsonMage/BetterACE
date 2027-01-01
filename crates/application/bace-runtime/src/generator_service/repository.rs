//! Read/allocation adapter port; production SQL remains in bace-db-sqlite.
use bace_db_sqlite::StoreError;
use bace_persistence::StoredAggregate;
use std::future::Future;

#[derive(Debug, thiserror::Error)]
pub enum GeneratorIdAllocationError {
    #[error("generator ID allocation writer contended before commit")]
    Contended,
    #[error("{0}")]
    CommitUncertain(String),
    #[error("{0}")]
    Failed(String),
}

pub trait GeneratorRepository: Send + Sync + 'static {
    fn allocate(
        &self,
        count: u16,
    ) -> impl Future<Output = Result<Vec<u32>, GeneratorIdAllocationError>> + Send;
    fn load(&self, id: u32)
    -> impl Future<Output = Result<Option<StoredAggregate>, String>> + Send;
}
impl GeneratorRepository for bace_db_sqlite::SqliteStore {
    async fn allocate(&self, count: u16) -> Result<Vec<u32>, GeneratorIdAllocationError> {
        self.allocate_dynamic_ids(count).await.map_err(|error| {
            if error.writer_contended() {
                GeneratorIdAllocationError::Contended
            } else if matches!(error, StoreError::CommitUncertain(_)) {
                GeneratorIdAllocationError::CommitUncertain(error.to_string())
            } else {
                GeneratorIdAllocationError::Failed(error.to_string())
            }
        })
    }
    async fn load(&self, id: u32) -> Result<Option<StoredAggregate>, String> {
        bace_db_sqlite::SqliteStore::load(self, id)
            .await
            .map_err(|e| e.to_string())
    }
}

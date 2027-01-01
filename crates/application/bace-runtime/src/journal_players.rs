//! Standalone CP04 session service. The blocking owner is separate from
//! password hashing, the reactor and simulation. Only typed jobs enter it.
use crate::saves::{SaveBackend, SaveFailure};
use bace_auth::{AccountName, AccountRecord, AccountRepository, CreateAccountOutcome, NewAccount};
use bace_db_journal::{Error, PlayerDatabase, SummaryReader};
use bace_persistence::{
    CharacterLease, CharacterLoad, InventoryLoadLimits, InventoryOperation, LoadedInventory,
    OnlineLoginReceipt, OperationOutcome, OwnedSaveBatch, PlayerSummary, SaveAck, SaveSnapshot,
};
use bace_types::ObjectIdentity;
use std::{sync::Arc, thread};
use tokio::sync::{Semaphore, mpsc, oneshot};

const MAX_BYTES: usize = 64 << 20;
const MAX_ROWS: usize = 1024;
type Job = Box<dyn FnOnce(&mut PlayerDatabase) + Send>;
enum Message {
    Run(Job),
    Drain,
}

pub struct PlayerWorker {
    pub handle: PlayerStore,
    worker: thread::JoinHandle<Result<(), Error>>,
}

#[derive(Clone)]
pub struct PlayerStore {
    tx: mpsc::Sender<Message>,
    queries: Arc<Semaphore>,
    bytes: Arc<Semaphore>,
    save_bytes: Arc<Semaphore>,
    accounts: bace_db_journal::AccountReader,
    summaries: SummaryReader,
}

impl PlayerWorker {
    pub fn start(mut db: PlayerDatabase) -> Result<Self, Error> {
        // Reserve a slot for the serial save dispatcher even at login saturation.
        let (tx, mut rx) = mpsc::channel(16);
        let handle = PlayerStore {
            tx,
            queries: Arc::new(Semaphore::new(15)),
            bytes: Arc::new(Semaphore::new(MAX_BYTES)),
            save_bytes: Arc::new(Semaphore::new(MAX_BYTES)),
            accounts: db.account_reader(),
            summaries: db.summary_reader(),
        };
        let worker = thread::Builder::new()
            .name("journal-players".into())
            .spawn(move || {
                while let Some(message) = rx.blocking_recv() {
                    match message {
                        Message::Run(job) => job(&mut db),
                        Message::Drain => rx.close(),
                    }
                }
                db.drain()
            })?;
        Ok(Self { handle, worker })
    }
    /// First close and join the save dispatcher. Accepted requests finish
    /// even if their response receiver timed out.
    pub async fn shutdown(self) -> Result<(), Error> {
        let _ = self.handle.tx.send(Message::Drain).await;
        tokio::task::spawn_blocking(move || self.worker.join())
            .await
            .map_err(|_| Error::Poisoned)?
            .map_err(|_| Error::Poisoned)?
    }
}

impl PlayerStore {
    pub fn summaries(&self) -> SummaryReader {
        self.summaries.clone()
    }

    async fn submit<T: Send + 'static>(
        &self,
        save: bool,
        bytes: usize,
        f: impl FnOnce(&mut PlayerDatabase) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        if bytes > MAX_BYTES {
            return Err(Error::Invalid("request bytes"));
        }
        let slot = if save {
            None
        } else {
            Some(
                self.queries
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| Error::Full)?,
            )
        };
        let pool = if save { &self.save_bytes } else { &self.bytes };
        let budget = pool
            .clone()
            .try_acquire_many_owned(bytes as u32)
            .map_err(|_| Error::Full)?;
        let (send, recv) = oneshot::channel();
        let job = Message::Run(Box::new(move |db| {
            let result = f(db);
            drop((slot, budget));
            let _ = send.send(result);
        }));
        self.tx.try_send(job).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => Error::Full,
            mpsc::error::TrySendError::Closed(_) => Error::Poisoned,
        })?;
        recv.await
            .map_err(|_| Error::Uncertain(std::io::Error::other("journal owner stopped")))?
    }
    pub async fn allocate_player_id(&self) -> Result<u32, Error> {
        self.submit(false, 0, PlayerDatabase::allocate_player_id)
            .await
    }
    pub async fn register(
        &self,
        rows: Vec<(ObjectIdentity, Vec<u8>)>,
        slot: Option<u16>,
        maximum: u16,
    ) -> Result<CharacterLease, Error> {
        if rows.len() > MAX_ROWS {
            return Err(Error::Invalid("registration rows"));
        }
        let bytes = rows
            .iter()
            .fold(0usize, |n, (_, b)| n.saturating_add(b.capacity()));
        self.submit(false, bytes, move |db| db.register(&rows, slot, maximum))
            .await
    }
    pub async fn roster(&self, account: u64) -> Result<Vec<PlayerSummary>, Error> {
        self.submit(false, 0, move |db| db.roster(account)).await
    }
    pub async fn character_lease(&self, id: u32) -> Result<Option<CharacterLease>, Error> {
        self.submit(false, 0, move |db| db.character_lease(id))
            .await
    }
    pub async fn begin_login(
        &self,
        account: u64,
        lease: CharacterLease,
    ) -> Result<CharacterLoad, Error> {
        self.submit(false, 0, move |db| db.begin_login(account, lease))
            .await
    }
    pub async fn inventory_for_login(
        &self,
        l: CharacterLease,
        limits: InventoryLoadLimits,
    ) -> Result<LoadedInventory, Error> {
        self.submit(false, 0, move |db| db.inventory(l, limits))
            .await
    }
    pub async fn finish_login(&self, l: CharacterLease) -> Result<OnlineLoginReceipt, Error> {
        self.submit(false, 0, move |db| db.finish_login(l)).await
    }
    pub async fn abort_loading(&self, l: CharacterLease) -> Result<CharacterLease, Error> {
        self.submit(false, 0, move |db| db.abort_loading(l)).await
    }
    pub async fn begin_logout(&self, l: CharacterLease) -> Result<CharacterLease, Error> {
        self.submit(false, 0, move |db| db.begin_logout(l)).await
    }
    pub async fn finish_logout(
        &self,
        l: CharacterLease,
        s: SaveSnapshot,
    ) -> Result<(CharacterLease, SaveAck), Error> {
        self.submit(false, s.bytes.capacity(), move |db| db.finish_logout(l, s))
            .await
    }
}

impl AccountRepository for PlayerStore {
    type Error = Error;
    async fn find_by_name(&self, name: &AccountName) -> Result<Option<AccountRecord>, Error> {
        self.accounts.find(name)
    }
    async fn create(&self, account: NewAccount) -> Result<CreateAccountOutcome, Error> {
        self.submit(false, 0, move |db| db.create_account(account))
            .await
    }
}

fn failure(e: Error) -> SaveFailure {
    SaveFailure::Storage {
        uncertain: matches!(e, Error::Uncertain(_) | Error::Poisoned | Error::Corrupt(_)),
        message: e.to_string(),
    }
}

fn size(s: &[SaveSnapshot]) -> Result<usize, SaveFailure> {
    if s.len() > MAX_ROWS {
        return Err(failure(Error::Invalid("snapshot count")));
    }
    let bytes = s
        .iter()
        .fold(0usize, |n, s| n.saturating_add(s.bytes.len()));
    if bytes > MAX_BYTES {
        return Err(failure(Error::Invalid("snapshot bytes")));
    }
    Ok(bytes)
}
fn save(db: &mut PlayerDatabase, b: OwnedSaveBatch) -> Result<Vec<SaveAck>, Error> {
    db.commit_group(&[b])?
        .pop()
        .ok_or(Error::Corrupt("missing save outcome"))?
}
impl SaveBackend for PlayerStore {
    async fn owned_batch(&self, b: &OwnedSaveBatch) -> Result<Vec<SaveAck>, SaveFailure> {
        if b.leases.len() != 1
            || b.item_identities.len() > MAX_ROWS
            || b.participants.len() > MAX_ROWS
        {
            return Err(failure(Error::Invalid("owner bounds")));
        }
        let bytes = size(&b.snapshots)?;
        let b = b.clone();
        self.submit(true, bytes, move |db| save(db, b))
            .await
            .map_err(failure)
    }
    async fn owned_routine(
        &self,
        l: CharacterLease,
        s: &SaveSnapshot,
    ) -> Result<SaveAck, SaveFailure> {
        let bytes = size(std::slice::from_ref(s))?;
        let s = s.clone();
        self.submit(true, bytes, move |db| {
            let id = l.character_id;
            let b = OwnedSaveBatch {
                actor_identity: Some(db.identity(id)?),
                item_identities: vec![],
                participants: vec![id],
                leases: vec![l],
                snapshots: vec![s],
            };
            save(db, b)?
                .pop()
                .ok_or(Error::Corrupt("missing player acknowledgement"))
        })
        .await
        .map_err(failure)
    }
    async fn inventory(&self, op: &InventoryOperation) -> Result<OperationOutcome, SaveFailure> {
        if op.leases.len() > 2 || op.transfers.len() > MAX_ROWS || op.operation_id.len() > 128 {
            return Err(failure(Error::Invalid("inventory bounds")));
        }
        let bytes = size(&op.snapshots)?;
        let op = op.clone();
        self.submit(false, bytes, move |db| db.inventory_operation(&op))
            .await
            .map_err(failure)
    }
    async fn routine(&self, _: &[SaveSnapshot]) -> Result<Vec<SaveAck>, SaveFailure> {
        Err(failure(Error::Invalid("requires an ownership fence")))
    }
    async fn valuable(&self, _: &str, _: &[SaveSnapshot]) -> Result<OperationOutcome, SaveFailure> {
        Err(failure(Error::Invalid(
            "requires typed operation with participants",
        )))
    }
}
#[cfg(test)]
mod tests;

//! Opt-in read-only storage endpoint. The content worker and summary reader
//! never enter the simulation, login pool or save queue.
use crate::pack_io::PreparedPack;
use bace_admin::storage::{self, Failure, Job, Query};
use bace_config::StorageApiConfig;
use bace_storage_codec::{PackError, PackGeneration, PackKey, PackLimits, PackLookup};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};

pub enum Players {
    Journal(bace_db_journal::SummaryReader),
    Sqlite(bace_db_sqlite::SummaryReader),
}
pub struct Service {
    pack: watch::Sender<Arc<Head>>,
    http: JoinHandle<std::io::Result<()>>,
    worker: JoinHandle<()>,
}
struct Head {
    hash: String,
    generation: Arc<PackGeneration>,
}
impl Head {
    fn new(pack: &PreparedPack, hash: [u8; 32]) -> Self {
        Self {
            generation: pack.generation.clone(),
            hash: hash.iter().map(|b| format!("{b:02x}")).collect(),
        }
    }
    fn content(&self, q: Query) -> Result<Value, Failure> {
        let revision = self.generation.revision().to_string();
        match q {
            Query::Head => Ok(json!({"revision":revision,"manifest_hash":self.hash})),
            Query::Weenie(id) => {
                let key = PackKey {
                    namespace: 1,
                    id: u64::from(id),
                };
                let lookup = self.generation.lookup(key).map_err(pack_error)?;
                let mut value = template(key, lookup)?;
                value["revision"] = revision.into();
                Ok(value)
            }
            Query::Page { limit, cursor } => {
                if cursor.as_ref().is_some_and(|(h, _)| h != &self.hash) {
                    return Err(Failure::Stale);
                }
                let after = PackKey {
                    namespace: 1,
                    id: cursor.map_or(0, |(_, id)| u64::from(id)),
                };
                let records = self
                    .generation
                    .scan_bounded(Some(after), limit, 2 << 20)
                    .map_err(pack_error)?;
                let mut next = None;
                let mut items = Vec::new();
                for (key, value) in records {
                    if key.namespace != 1 {
                        next = None;
                        break;
                    }
                    next = Some(u32::try_from(key.id).map_err(|_| Failure::Unavailable)?);
                    if matches!(value, PackLookup::Tombstone) {
                        continue;
                    }
                    items.push(template(key, value)?);
                }
                Ok(
                    json!({"manifest_hash":self.hash,"revision":revision,"items":items,"after_wcid":next}),
                )
            }
            Query::Player(_) => Err(Failure::Unavailable),
        }
    }
}
fn pack_error(e: PackError) -> Failure {
    if matches!(e, PackError::Limit(_)) {
        Failure::TooLarge
    } else {
        Failure::Unavailable
    }
}
fn template(key: PackKey, lookup: PackLookup) -> Result<Value, Failure> {
    let PackLookup::Record(record) = lookup else {
        return Err(Failure::Missing);
    };
    if record.bytes().len() > 2 << 20 {
        return Err(Failure::TooLarge);
    }
    let t = bace_content_tools::decode(record.bytes()).map_err(|_| Failure::Unavailable)?;
    if u64::from(t.weenie_id) != key.id || t.class_name.len() > 256 {
        return Err(Failure::Unavailable);
    }
    Ok(json!({"wcid":t.weenie_id,"class_name":t.class_name,"weenie_type":t.weenie_type}))
}
async fn handle(
    q: Query,
    players: Option<&Players>,
    head: &watch::Receiver<Arc<Head>>,
) -> Result<Vec<u8>, Failure> {
    let result = if let Query::Player(guid) = q {
        let id = bace_types::ObjectGuid(guid);
        let (name, version) = match players.ok_or(Failure::Unavailable)? {
            Players::Journal(j) => j.summary(id).map_err(|_| Failure::Unavailable)?,
            Players::Sqlite(s) => s.summary(id).await.map_err(|_| Failure::Unavailable)?,
        }
        .ok_or(Failure::Missing)?;
        json!({"guid":guid.to_string(),"name":name,"version":version.to_string()})
    } else {
        let pinned = head.borrow().clone();
        tokio::task::spawn_blocking(move || pinned.content(q))
            .await
            .map_err(|_| Failure::Unavailable)??
    };
    serde_json::to_vec(&result).map_err(|_| Failure::Unavailable)
}
impl Service {
    pub async fn start(
        config: StorageApiConfig,
        pack: &PreparedPack,
        pressure: Arc<AtomicBool>,
        players: Option<Players>,
    ) -> Result<Option<Self>, String> {
        config.validate().map_err(|e| e.to_string())?;
        if !config.enabled {
            return Ok(None);
        }
        if config.player_summaries != players.is_some() {
            return Err("storage reader configuration mismatch".into());
        }
        let hash = pack
            .manifest
            .content_hash(PackLimits::default())
            .map_err(|e| e.to_string())?;
        let bind = config.bind_address;
        let access = tokio::task::spawn_blocking(move || storage::Access::load(config))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let socket = tokio::net::TcpListener::bind(bind)
            .await
            .map_err(|e| e.to_string())?;
        let (tx, mut jobs) = mpsc::channel::<Job>(8);
        let (pack, head) = watch::channel(Arc::new(Head::new(pack, hash)));
        let worker = tokio::spawn(async move {
            while let Some(job) = jobs.recv().await {
                if job.reply.is_closed() {
                    continue;
                }
                let result = if pressure.load(Ordering::Acquire) || Instant::now() >= job.deadline {
                    Err(Failure::Unavailable)
                } else {
                    handle(job.query, players.as_ref(), &head).await
                };
                let _ = job.reply.send(result);
            }
        });
        let http = tokio::spawn(storage::serve(socket, access, tx));
        Ok(Some(Self { pack, worker, http }))
    }
    pub(crate) fn publish(&self, p: &PreparedPack, hash: [u8; 32]) {
        self.pack.send_replace(Arc::new(Head::new(p, hash)));
    }
    pub fn healthy(&self) -> bool {
        !self.worker.is_finished() && !self.http.is_finished()
    }
    pub async fn shutdown(mut self) {
        self.http.abort();
        self.worker.abort();
        let _ = (&mut self.http).await;
        let _ = (&mut self.worker).await;
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.http.abort();
        self.worker.abort();
    }
}

#[cfg(test)]
mod tests;

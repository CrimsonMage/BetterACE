//! Storage integrations use dedicated client credentials. Nothing here can
//! access the host console or construct a write request.
use crate::{HostError, ensure_private_directory};
use axum::body::Body;
use bace_config::StorageApiConfig;
use hyper::{
    Method, Request, Response, StatusCode as Status, header, server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use std::{
    convert::Infallible,
    fs,
    io::Read,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::timeout,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Query {
    Head,
    Weenie(u32),
    Page {
        limit: usize,
        cursor: Option<(String, u32)>,
    },
    Player(u64),
}
#[derive(Debug)]
pub enum Failure {
    Missing,
    Unavailable,
    Stale,
    TooLarge,
}
pub struct Job {
    pub query: Query,
    pub reply: oneshot::Sender<Result<Vec<u8>, Failure>>,
    pub deadline: Instant,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Client {
    token: String,
    #[serde(default)]
    content: bool,
    #[serde(default)]
    players: Vec<u64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    clients: Vec<Client>,
}
struct Grant {
    client: Client,
    bucket: Mutex<(Instant, f64)>,
}
pub struct Access {
    config: StorageApiConfig,
    grants: Vec<Grant>,
}
impl Access {
    pub fn load(config: StorageApiConfig) -> Result<Self, HostError> {
        config.validate().map_err(|_| HostError::Credentials)?;
        if !config.enabled {
            return Err(HostError::Credentials);
        }
        let path = &config.credentials_file;
        ensure_private_directory(path.parent().ok_or(HostError::Permissions)?)?;
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file() || meta.len() > 65536 {
            return Err(HostError::Permissions);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err(HostError::Permissions);
            }
        }
        let mut source = String::new();
        fs::File::open(path)?
            .take(65537)
            .read_to_string(&mut source)?;
        if source.len() > 65536 {
            return Err(HostError::Credentials);
        }
        let f: File = toml::from_str(&source).map_err(|_| HostError::Credentials)?;
        if f.version != 1 || !(1..=32).contains(&f.clients.len()) {
            return Err(HostError::Credentials);
        }
        let mut grants: Vec<Grant> = Vec::new();
        for client in f.clients {
            if !hex(&client.token)
                || client.players.len() > 256
                || client
                    .players
                    .iter()
                    .any(|&id| !bace_types::ObjectGuid(id).is_durable())
                || (!client.content && client.players.is_empty())
                || grants.iter().any(|g| g.client.token == client.token)
            {
                return Err(HostError::Credentials);
            }
            grants.push(Grant {
                client,
                bucket: Mutex::new((Instant::now(), 10.0)),
            });
        }
        Ok(Self { config, grants })
    }
    fn authorize<B>(&self, r: &Request<B>) -> Result<Query, Status> {
        if r.method() != Method::GET {
            return Err(Status::METHOD_NOT_ALLOWED);
        }
        let h = r.headers();
        if h.contains_key(header::TRANSFER_ENCODING)
            || h.get(header::CONTENT_LENGTH).is_some_and(|v| v != "0")
            || r.uri().path().len() > 256
            || r.uri().query().is_some_and(|q| q.len() > 160)
        {
            return Err(Status::BAD_REQUEST);
        }
        let mut credentials = h.get_all(header::AUTHORIZATION).iter();
        let token = credentials
            .next()
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .filter(|s| hex(s))
            .ok_or(Status::UNAUTHORIZED)?;
        if credentials.next().is_some() {
            return Err(Status::UNAUTHORIZED);
        }
        let g = self
            .grants
            .iter()
            .find(|g| bool::from(g.client.token.as_bytes().ct_eq(token.as_bytes())))
            .ok_or(Status::UNAUTHORIZED)?;
        let mut bucket = g.bucket.lock().map_err(|_| Status::SERVICE_UNAVAILABLE)?;
        let now = Instant::now();
        let left = (bucket.1 + now.duration_since(bucket.0).as_secs_f64() * 5.).min(10.);
        if left < 1. {
            return Err(Status::TOO_MANY_REQUESTS);
        }
        *bucket = (now, left - 1.);
        drop(bucket);
        let path = r.uri().path();
        let q = r.uri().query();
        if q.is_some() && path != "/v1/content/weenies" {
            return Err(Status::BAD_REQUEST);
        }
        if let Some(id) = path
            .strip_prefix("/v1/players/")
            .and_then(|s| s.strip_suffix("/summary"))
        {
            if !self.config.player_summaries {
                return Err(Status::NOT_FOUND);
            }
            if g.client.players.is_empty() {
                return Err(Status::FORBIDDEN);
            }
            let id = number::<u64>(id)?;
            if !g.client.players.contains(&id) {
                return Err(Status::NOT_FOUND);
            }
            return Ok(Query::Player(id));
        }
        if !self.config.content || !path.starts_with("/v1/content/") {
            return Err(Status::NOT_FOUND);
        }
        if !g.client.content {
            return Err(Status::FORBIDDEN);
        }
        match path {
            "/v1/content/head" => Ok(Query::Head),
            "/v1/content/weenies" => page(q),
            _ => path
                .strip_prefix("/v1/content/weenies/")
                .ok_or(Status::NOT_FOUND)
                .and_then(number)
                .map(Query::Weenie),
        }
    }
}
fn hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}
fn number<T: std::str::FromStr>(s: &str) -> Result<T, Status> {
    if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Status::BAD_REQUEST);
    }
    s.parse().map_err(|_| Status::BAD_REQUEST)
}
fn page(q: Option<&str>) -> Result<Query, Status> {
    let (mut limit, mut hash, mut after) = (None, None, None);
    if let Some(q) = q {
        for part in q.split('&') {
            match part.split_once('=') {
                Some(("limit", s)) if limit.is_none() => limit = Some(number(s)?),
                Some(("manifest_hash", s)) if hash.is_none() && hex(s) => hash = Some(s.to_owned()),
                Some(("after_wcid", s)) if after.is_none() => after = Some(number(s)?),
                _ => return Err(Status::BAD_REQUEST),
            }
        }
    }
    let limit = limit.unwrap_or(32);
    if limit > 64 || after.is_some() != hash.is_some() {
        return Err(Status::BAD_REQUEST);
    }
    Ok(Query::Page {
        limit,
        cursor: hash.zip(after),
    })
}

async fn dispatch<B>(
    access: &Access,
    jobs: &mpsc::Sender<Job>,
    r: Request<B>,
) -> Result<Vec<u8>, Status> {
    let query = access.authorize(&r)?;
    let (reply, rx) = oneshot::channel();
    let budget = Duration::from_millis(250);
    jobs.try_send(Job {
        query,
        reply,
        deadline: Instant::now() + budget,
    })
    .map_err(|_| Status::SERVICE_UNAVAILABLE)?;
    let bytes = timeout(budget, rx)
        .await
        .map_err(|_| Status::SERVICE_UNAVAILABLE)?
        .map_err(|_| Status::SERVICE_UNAVAILABLE)?
        .map_err(|e| match e {
            Failure::Missing => Status::NOT_FOUND,
            Failure::Stale => Status::CONFLICT,
            Failure::Unavailable => Status::SERVICE_UNAVAILABLE,
            Failure::TooLarge => Status::PAYLOAD_TOO_LARGE,
        })?;
    if bytes.len() > 65536 {
        return Err(Status::PAYLOAD_TOO_LARGE);
    }
    Ok(bytes)
}
pub async fn serve(
    listener: TcpListener,
    access: Access,
    jobs: mpsc::Sender<Job>,
) -> std::io::Result<()> {
    if !listener.local_addr()?.ip().is_loopback() {
        return Err(std::io::Error::other("loopback required"));
    }
    let access = Arc::new(access);
    let mut workers = JoinSet::new();
    loop {
        tokio::select! {
            _=workers.join_next(),if !workers.is_empty()=>{},
            next=listener.accept(),if workers.len()<8=>{
                let (socket,_)=next?;
                let a=access.clone();let tx=jobs.clone();
                workers.spawn(async move{
                    let service=service_fn(move |r|{
                        let a=a.clone();let tx=tx.clone();
                        async move{
                            let (status,bytes)=match dispatch(&a,&tx,r).await{
                                Ok(data)=>(Status::OK,data),Err(s)=>(s,b"{}".to_vec())
                            };
                            let mut res=Response::new(Body::from(bytes));
                            *res.status_mut()=status;
                            res.headers_mut().insert(header::CONTENT_TYPE,header::HeaderValue::from_static("application/json"));
                            res.headers_mut().insert(header::CACHE_CONTROL,header::HeaderValue::from_static("no-store"));
                            Ok::<_,Infallible>(res)
                        }
                    });
                    let mut http=http1::Builder::new();
                    http.keep_alive(false).max_buf_size(8192).max_headers(32);
                    let _=timeout(Duration::from_secs(2),http.serve_connection(TokioIo::new(socket),service)).await;
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;

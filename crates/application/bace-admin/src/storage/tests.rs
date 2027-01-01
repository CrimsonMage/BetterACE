use super::*;
fn access() -> Access {
    Access {
        config: StorageApiConfig {
            enabled: true,
            content: true,
            player_summaries: true,
            ..Default::default()
        },
        grants: ["a", "b"]
            .into_iter()
            .map(|s| Grant {
                client: Client {
                    token: s.repeat(64),
                    content: s == "a",
                    players: if s == "b" { vec![4294967297] } else { vec![] },
                },
                bucket: Mutex::new((Instant::now(), 10.)),
            })
            .collect(),
    }
}
fn request(token: &str, url: &str) -> Request<()> {
    Request::builder()
        .uri(url)
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", token.repeat(64)),
        )
        .body(())
        .unwrap()
}
#[test]
fn grants_and_input_limits_precede_storage() {
    let a = access();
    let player = "/v1/players/4294967297/summary";
    let head = "/v1/content/head";
    let mut bad = request("a", head);
    bad.headers_mut()
        .append(header::AUTHORIZATION, "duplicate".parse().unwrap());
    assert_eq!(a.authorize(&bad), Err(Status::UNAUTHORIZED));
    assert_eq!(a.authorize(&request("c", head)), Err(Status::UNAUTHORIZED));
    assert_eq!(a.authorize(&request("a", player)), Err(Status::FORBIDDEN));
    assert_eq!(a.authorize(&request("b", head)), Err(Status::FORBIDDEN));
    assert_eq!(
        a.authorize(&request("b", player)),
        Ok(Query::Player(4294967297))
    );
    assert_eq!(a.authorize(&request("a", head)), Ok(Query::Head));
    assert_eq!(
        a.authorize(&request("b", "/v1/players/4294967298/summary")),
        Err(Status::NOT_FOUND)
    );
    for q in [
        "limit=0",
        "limit=01",
        "limit=65",
        "limit=1&limit=2",
        "after_wcid=1",
        "sql=1",
    ] {
        assert_eq!(page(Some(q)), Err(Status::BAD_REQUEST));
    }
    let mut write = request("a", head);
    *write.method_mut() = Method::POST;
    assert_eq!(a.authorize(&write), Err(Status::METHOD_NOT_ALLOWED));
}

#[tokio::test]
async fn rejected_requests_and_overload_do_not_reach_backend() {
    let a = access();
    let (tx, mut rx) = mpsc::channel(1);
    let head = "/v1/content/head";
    assert_eq!(
        dispatch(&a, &tx, request("b", head)).await,
        Err(Status::FORBIDDEN)
    );
    assert!(rx.try_recv().is_err());
    let run = dispatch(&a, &tx, request("a", head));
    let backend = async {
        assert_eq!(tx.capacity(), 0);
        assert_eq!(
            dispatch(&a, &tx, request("a", head)).await,
            Err(Status::SERVICE_UNAVAILABLE)
        );
        let job = rx.recv().await.unwrap();
        assert_eq!(job.query, Query::Head);
        job.reply.send(Ok(vec![1; 65537])).unwrap();
    };
    let (reply, ()) = tokio::join!(biased;run,backend);
    assert_eq!(reply, Err(Status::PAYLOAD_TOO_LARGE));
}

#[cfg(unix)]
#[test]
fn credentials_require_private_modes_and_unique_scopes() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("integrations");
    ensure_private_directory(&dir).unwrap();
    let path = dir.join("clients.toml");
    let config = StorageApiConfig {
        enabled: true,
        content: true,
        credentials_file: path.clone(),
        ..Default::default()
    };
    let entry = format!("[[clients]]\ntoken='{}'\ncontent=true\n", "a".repeat(64));
    fs::write(&path, format!("version=1\n{entry}")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Access::load(config.clone()).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    Access::load(config.clone()).unwrap();
    fs::write(&path, format!("version=1\n{entry}{entry}")).unwrap();
    assert!(Access::load(config).is_err());
}

use super::*;
use bace_storage_codec::{PackManifest, PackRecord, compile_pack};

#[tokio::test]
async fn disabled_service_needs_no_credentials_and_queries_pin_accepted_content() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = bace_content_tools::compile(
        "schema_version = 1\nweenie_id = 1\nclass_name = 'test'\nweenie_type = 10\n[properties]\n",
    )
    .unwrap();
    let key = PackKey {
        namespace: 1,
        id: 1,
    };
    let limits = PackLimits::default();
    let base = compile_pack(
        dir.path(),
        [Ok(PackRecord {
            key,
            schema: 1,
            value: Some(bytes),
        })],
        limits,
    )
    .unwrap();
    let manifest = PackManifest {
        version: 1,
        generation: 1,
        base,
        deltas: vec![],
    };
    let pack = PreparedPack {
        generation: Arc::new(manifest.open(dir.path(), limits).unwrap()),
        manifest,
    };
    let config = StorageApiConfig {
        credentials_file: dir.path().join("absent"),
        ..Default::default()
    };
    let pressure = Arc::new(AtomicBool::new(false));
    assert!(
        Service::start(config, &pack, pressure, None)
            .await
            .unwrap()
            .is_none()
    );
    let head = Head::new(&pack, pack.manifest.content_hash(limits).unwrap());
    let item = head.content(Query::Weenie(1)).unwrap();
    assert_eq!(item["class_name"], "test");
    assert!(matches!(
        head.content(Query::Weenie(2)),
        Err(Failure::Missing)
    ));
    let page = head
        .content(Query::Page {
            limit: 1,
            cursor: None,
        })
        .unwrap();
    assert_eq!(page["items"][0]["wcid"], 1);
    assert_eq!(page["after_wcid"], 1);
    let stale = Query::Page {
        limit: 1,
        cursor: Some(("0".repeat(64), 1)),
    };
    assert!(matches!(head.content(stale), Err(Failure::Stale)));
}

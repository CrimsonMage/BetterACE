use super::*;

fn inventory() -> Inventory {
    Inventory {
        version: 1,
        repository: "https://github.com/ACEmulator/ACE".into(),
        commit: "pin".into(),
        source_count: 1,
        sources: vec![Source {
            source: "Source/Network.cs".into(),
            sha256: "a".repeat(64),
            git_blob: "b".repeat(40),
            owner: "bace-wire".into(),
            status: "unsupported".into(),
            evidence: vec![],
            identifiers: vec![],
            handlers: vec![],
        }],
    }
}

#[test]
fn pinned_fixture_sources_must_be_listed_with_matching_hashes() {
    let temp = tempfile::tempdir().unwrap();
    let inventory = inventory();
    let fixture = temp.path().join("movement.json");
    let check = || check_fixture_sources(temp.path(), &inventory).unwrap();
    fs::write(
        &fixture,
        r#"{"commit":"pin","source_sha256":{"Source/New.cs":"ab","Source/Network.cs":"cd"}}"#,
    )
    .unwrap();
    let errors = check();
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().any(|e| e.contains("Source/New.cs missing")));
    assert!(
        errors
            .iter()
            .any(|e| e.contains("Source/Network.cs SHA-256 differs"))
    );

    fs::write(
        &fixture,
        serde_json::json!({"commit":"pin","source_sha256":{"Source/Network.cs":"a".repeat(64)}})
            .to_string(),
    )
    .unwrap();
    fs::write(
        temp.path().join("gdle.json"),
        r#"{"commit":"other","source_sha256":{"Source/Other.cpp":"ab"}}"#,
    )
    .unwrap();
    assert!(check().is_empty());
}

#[test]
fn claimed_coverage_needs_real_evidence_and_known_owner() {
    let temp = tempfile::tempdir().unwrap();
    let mut inventory = inventory();
    let owners = BTreeSet::from(["bace-wire"]);
    assert!(validate(temp.path(), &inventory, "pin", &owners).is_empty());
    inventory.sources[0].status = "implemented".into();
    assert!(!validate(temp.path(), &inventory, "pin", &owners).is_empty());
    inventory.sources[0].evidence = vec!["fixture.json".into()];
    assert!(!validate(temp.path(), &inventory, "pin", &owners).is_empty());
    fs::write(temp.path().join("fixture.json"), "{}").unwrap();
    assert!(validate(temp.path(), &inventory, "pin", &owners).is_empty());
    inventory.sources[0].owner = "unassigned".into();
    assert!(!validate(temp.path(), &inventory, "pin", &owners).is_empty());
}

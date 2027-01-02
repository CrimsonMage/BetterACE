//! Offline structural validation of the pinned networking coverage register.
mod actions;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Deserialize)]
struct Inventory {
    version: u32,
    repository: String,
    commit: String,
    source_count: usize,
    sources: Vec<Source>,
}
#[derive(Deserialize)]
struct Source {
    source: String,
    sha256: String,
    git_blob: String,
    owner: String,
    status: String,
    evidence: Vec<String>,
    identifiers: Vec<String>,
    handlers: Vec<String>,
}

#[derive(Deserialize)]
struct Fixture {
    commit: Option<String>,
    #[serde(default)]
    source_sha256: BTreeMap<String, String>,
}

pub fn check() -> Result<(), Vec<String>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let inspect = || -> Result<(), Box<dyn std::error::Error>> {
        let manifest: Inventory = toml::from_str(&fs::read_to_string(
            root.join("docs/network-coverage.toml"),
        )?)?;
        let baseline: toml::Value =
            toml::from_str(&fs::read_to_string(root.join("docs/baselines.toml"))?)?;
        let architecture: toml::Value =
            toml::from_str(&fs::read_to_string(root.join("architecture.toml"))?)?;
        let owners: BTreeSet<_> = architecture["crates"]
            .as_array()
            .ok_or("crate inventory absent")?
            .iter()
            .filter_map(|v| v["name"].as_str())
            .collect();
        let mut errors = validate(
            &root,
            &manifest,
            baseline["ace"]["commit"].as_str().ok_or("ACE pin absent")?,
            &owners,
        );
        let ledger = toml::from_str(&fs::read_to_string(root.join("docs/action-coverage.toml"))?)?;
        errors.extend(actions::validate(&root, &manifest, &ledger));
        errors.extend(check_fixture_sources(
            &root.join("tools/bace-compat/fixtures"),
            &manifest,
        )?);
        if !errors.is_empty() {
            return Err(errors.join("\n").into());
        }
        Ok(())
    };
    inspect().map_err(|e| vec![format!("network coverage: {e}")])
}

// Match network_inventory.py's fixture selection without a network or ACE checkout.
fn check_fixture_sources(
    directory: &Path,
    inventory: &Inventory,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let sources: BTreeMap<_, _> = inventory
        .sources
        .iter()
        .map(|row| (row.source.as_str(), row.sha256.as_str()))
        .collect();
    let mut errors = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let fixture: Fixture = serde_json::from_slice(&fs::read(&path)?)
            .map_err(|err| format!("{}: {err}", path.display()))?;
        if fixture.commit.as_deref() != Some(inventory.commit.as_str()) {
            continue;
        }
        for (source, hash) in fixture.source_sha256 {
            let issue = match sources.get(source.as_str()) {
                None => "missing from docs/network-coverage.toml",
                Some(expected) if *expected != hash => {
                    "SHA-256 differs from docs/network-coverage.toml"
                }
                Some(_) => continue,
            };
            errors.push(format!("{}: {source} {issue}", path.display()));
        }
    }
    errors.sort();
    Ok(errors)
}

fn hex(value: &str, width: usize) -> bool {
    value.len() == width && value.bytes().all(|c| c.is_ascii_hexdigit())
}
fn validate(root: &Path, inventory: &Inventory, pin: &str, owners: &BTreeSet<&str>) -> Vec<String> {
    let mut errors = Vec::new();
    if inventory.version != 1
        || inventory.repository != "https://github.com/ACEmulator/ACE"
        || inventory.commit != pin
    {
        errors.push("inventory must name the official ACE baseline".into());
    }
    if inventory.sources.is_empty() || inventory.source_count != inventory.sources.len() {
        errors.push("source count does not match nonempty inventory".into());
    }
    let mut paths = BTreeSet::new();
    for source in &inventory.sources {
        if !paths.insert(&source.source)
            || !source.source.starts_with("Source/")
            || source.source.contains("..")
        {
            errors.push(format!("invalid or duplicate source {}", source.source));
        }
        if !hex(&source.sha256, 64) || !hex(&source.git_blob, 40) {
            errors.push(format!("missing source fingerprint: {}", source.source));
        }
        if !owners.contains(source.owner.as_str()) {
            errors.push(format!("unassigned source {}", source.source));
        }
        if !["unsupported", "foundation", "implemented"].contains(&source.status.as_str()) {
            errors.push(format!("invalid coverage status: {}", source.source));
        }
        if source.status != "unsupported" && source.evidence.is_empty() {
            errors.push(format!("coverage without evidence: {}", source.source));
        }
        for evidence in &source.evidence {
            if Path::new(evidence).is_absolute()
                || evidence.contains("..")
                || !root.join(evidence).is_file()
            {
                errors.push(format!("missing evidence {evidence}"));
            }
        }
    }
    errors
}

#[cfg(test)]
mod tests;

//! Keep the action ledger in step with the pinned enum and handler attributes.
//! Checking a path exists does not certify the semantics of its implementation.
use super::*;

#[derive(Deserialize)]
pub(super) struct Ledger {
    version: u32,
    ace_commit: String,
    summary: BTreeMap<String, usize>,
    actions: Vec<Action>,
}

#[derive(Deserialize)]
struct Action {
    name: String,
    opcode: String,
    ace_handler: String,
    bace_decoder: String,
    bace_route: String,
    status: String,
}

pub(super) fn validate(root: &Path, inventory: &Inventory, ledger: &Ledger) -> Vec<String> {
    let mut errors = vec![];
    if ledger.version != 1 || ledger.ace_commit != inventory.commit {
        errors.push("action ledger version or ACE pin mismatch".into());
    }
    let mut definitions = BTreeMap::new();
    let mut handlers = BTreeMap::new();
    for row in &inventory.sources {
        if row.source == "Source/ACE.Server/Network/GameAction/GameActionType.cs" {
            for id in &row.identifiers {
                match id.split_once('=') {
                    Some((name, code)) if definitions.insert(name, code).is_none() => {}
                    _ => errors.push(format!("invalid action definition {id}")),
                }
            }
        }
        for handler in &row.handlers {
            if let Some(name) = handler.strip_prefix("GameActionType.") {
                let name = name.split(',').next().unwrap_or_default().trim();
                handlers.insert(name, row.source.as_str());
            }
        }
    }
    if definitions.is_empty() || handlers.is_empty() {
        errors.push("missing GameAction definitions or handlers".into());
    }
    let mut counts = BTreeMap::from([("total".into(), ledger.actions.len())]);
    for row in &ledger.actions {
        let name = row.name.as_str();
        if definitions.remove(name) != Some(row.opcode.as_str()) {
            errors.push(format!("unknown, duplicate or mismatched action {name}"));
        }
        let handler = handlers.remove(name);
        if handler.is_some_and(|path| path != row.ace_handler) {
            errors.push(format!("wrong ACE action handler for {name}"));
        }
        match row.status.as_str() {
            "working" | "partial" => {
                for field in [&row.bace_decoder, &row.bace_route] {
                    let path = field.split(':').next().unwrap_or_default();
                    if !path.starts_with("crates/")
                        || path.contains("..")
                        || !root.join(path).is_file()
                    {
                        errors.push(format!("missing {name} action evidence {field}"));
                    }
                }
            }
            "no-handler" if handler.is_none() && row.ace_handler.is_empty() => {}
            _ => errors.push(format!("invalid action status for {name}")),
        }
        *counts.entry(row.status.replace('-', "_")).or_default() += 1;
    }
    for name in definitions
        .keys()
        .chain(handlers.keys())
        .collect::<BTreeSet<_>>()
    {
        errors.push(format!("missing action {name}"));
    }
    if counts != ledger.summary {
        errors.push("incorrect action ledger summary".into());
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_handler_cannot_be_omitted_or_marked_enum_only() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let inventory: Inventory =
            toml::from_str(include_str!("../../../../docs/network-coverage.toml")).unwrap();
        let mut ledger: Ledger =
            toml::from_str(include_str!("../../../../docs/action-coverage.toml")).unwrap();
        assert!(validate(&root, &inventory, &ledger).is_empty());
        let i = ledger
            .actions
            .iter()
            .position(|a| a.name == "RemoveSpellC2S")
            .unwrap();
        ledger.actions[i].status = "no-handler".into();
        assert!(
            validate(&root, &inventory, &ledger)
                .contains(&"invalid action status for RemoveSpellC2S".into())
        );
        ledger.actions.remove(i);
        assert!(
            validate(&root, &inventory, &ledger).contains(&"missing action RemoveSpellC2S".into())
        );
    }
}

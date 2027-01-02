# xtask

Status: implemented.

Checks crate ownership/dependencies, thin roots, macro/path bypasses, and 1000/1500 physical-line rules. Semantic gameplay invariants still require subsystem tests and review.

PACK-03 additionally enforces workspace unsafe forbid, lint inheritance for every package except the explicit codec deny exception, preservation of all other workspace lints, and the exact reviewed read-only mapping boundary. Unsafe code or lowered unsafe lints elsewhere, including inactive branches and macro bodies, are rejected. The mapping exception requires its SAFETY contract; expanding it requires an explicit policy/code review.

See root ARCHITECTURE.md and AGENTS.md for MUST rules.


The checker also validates `docs/network-coverage.toml`: official pin, source
fingerprints, unique entries, inventoried owners, explicit statuses and existing
evidence paths. It checks each source path and SHA-256 from the pinned ACE
fixtures in `tools/bace-compat/fixtures` against the inventory offline. CI also
checks the complete pinned network subtree and dependency blobs.

When fixtures add ACE dependencies, regenerate the inventory from the official
checkout at the commit in `docs/baselines.toml` and review the diff. New entries
default to `unsupported` until their evidence is reviewed.

```sh
python3 tools/bace-compat/oracle/network_inventory.py --source .reference/ACE-pinned
cargo xtask check
```

The offline check also compares `docs/action-coverage.toml` with every pinned
GameActionType name, opcode and registered handler. It rejects missing and
duplicate actions, stale counts and missing route files. A route still needs
its own behavior and authorization tests.

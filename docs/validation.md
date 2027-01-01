# Foundation validation

The production adapter now uses SQLite. Its tests create disposable database files. Earlier PostgreSQL results below apply to the previous backend.

Recorded 2026-10-07. These checks establish the implemented foundation's contracts, not whole-server parity or playability. No existing database was modified; integration suites created disposable local clusters/instances.

## Environment

- Rust/Cargo 1.96.1 through the complete `+stable` installation; the named pin lacked some binaries on that test machine.
- Linux 7.2.9-1-cachyos, x86_64, Intel Core i7-14700F, reported CPU governor `powersave`.
- PostgreSQL 18.6, private MariaDB 13.0.2, .NET SDK 10.0.302.
- Official source/data pins and local DAT hashes are in `baselines.toml`. Proprietary DATs and private database files are ignored and not included in this repository.

## Checks performed

```sh
cargo +stable fmt --all -- --check
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
cargo +stable test --locked --workspace
cargo +stable xtask check
BACE_MARIADB_BASEDIR="$PWD/.local/mariadb/usr" cargo +stable test --locked -p bace-import --test mariadb -- --ignored
BACE_DAT_DIRECTORY=/path/to/DATS cargo +stable test --locked -p bace-dat --test archive -- --ignored --nocapture
```

Formatting, Clippy and architecture checks passed. The final workspace run passed **130 tests**, with zero failures and four external-prerequisite tests ignored in that invocation. Those four passed in their explicit runs below. The architecture checker covers all 48 crates and 182 Rust files, root syntax, Cargo target aliases/examples/build scripts, dependency allowlists, module ownership/escape paths, includes and physical line counts. The largest Rust file is the pinned enum mapping `motion_names.rs`, 832 lines; no file has reached the split-planning threshold.

The default test suite includes real PostgreSQL CAS/idempotency, account uniqueness, durable content publication/quarantine/restart, reserved writer drain, bounded row-lock failure, starvation/fairness/backpressure and locked-worker shutdown. A separate adapter-isolation regression holds a save backend for at least 500 ms and until the dedicated synthetic simulation completes, then releases and drains the save; this tests thread isolation, not production mixed-load capacity. The four normally ignored external-prerequisite tests were also run separately: all three MariaDB tests and the actual DAT test passed. Local archives yielded 79,694 portal records, 805,348 cell records and 118 language records; actual outdoor landblocks were decoded too.

The pinned official C# oracle was regenerated in a temporary copy and matched the checked-in 66,449-byte fixture byte-for-byte, SHA256 `4def73f2eec5f007ff56a335ce3e524e0552aa06e8bf892955222e4425b57f26`. Its feature scope is listed in `../tools/bace-compat/README.md`; this is not evidence for unimplemented opcodes or session transcripts.

The BACE rename was checked across all 47 prefixed packages, imports, executable names, configuration examples, CI and the lockfile (`xtask` remains unprefixed). Original SQL migration bytes, upstream `ace_world` schema names and the official wire fixture were preserved. Both executable help commands and config validation pass. A disposable host-console process test provisioned credentials over stdin, rejected unauthenticated status access, signed in, restarted the foundation child through authenticated HTTP, observed a changed generation with `game_ready=false`, and shut down gracefully without a remaining child. This does not establish gameplay save-drain integration.

New foundation tests cover immutable `.bace` compilation, an independently generated format golden, lazy corruption detection, base/delta tombstones and restartable manifests; mapped-generation PostgreSQL acceptance; ownership fencing and idempotent offline cached XP; dedicated persistence-thread isolation and fairness; host authentication/CSRF/bounds; and blocked/retried child drain. xtask now also enforces the narrowly reviewed mmap unsafe boundary.

Earlier CLI smoke checks converted the all-property-family TOML fixture to binary and back, and converted unchanged official Arrow SQL plus complex SQL through a real private MariaDB instance into TOML/manifest directories. Temporary outputs were removed. Config validation and the finite synthetic worker also ran successfully.

## Synthetic measurement

```sh
cargo +stable run --release -p bace-server -- exercise --ticks 18000 --players 100 --bodies 1000
```

The final release run completed 18,000 fixed synthetic steps on the dedicated simulation thread. The 100-microsecond histogram placed p99 at **at most 100 microseconds**; maximum observed computation was **33.347 microseconds**. An earlier run before the final admission/shutdown changes had the same p99 bucket and a maximum of 115.02 microseconds. These were validation runs, not a controlled optimization comparison. No native-CPU or fast-math build flags were added. Measurements include bounded command intake and kernel computation; startup, scheduling sleep and external adapters are excluded.

This is ten minutes of **simulated** time executed unpaced, not a ten-minute paced endurance test. Actors eventually meet the synthetic wall; it is not a sustained authentic roaming workload. These measurements are not a SIMD comparison, an ACE resource-cost comparison or a production capacity result. Authentic DAT collision, UDP traffic, client correction, gameplay, save latency and mixed-load contention remain outside the measured workload. Full performance acceptance remains open.

## Not validated

No two-stock-client playable session, full official-world import, client movement/reconciliation oracle, production SIMD path, real gameplay persistence lifecycle, paced mixed-load endurance or measured resource advantage over ACE has been established. See `implementation-status.md` for the remaining implementation sequence.


## Networking expansion validation — 2026-10-07

The expanded workspace run passed **236 tests**, with zero failures and
5 external-prerequisite tests ignored in that invocation. The real DAT archive
suite and independent Python/system-zlib DDD suite were run explicitly and passed;
the three unchanged MariaDB import tests were not rerun for this networking change.
Default workspace tests include disposable PostgreSQL integration tests.

Commands used `RUSTUP_TOOLCHAIN=stable`, which is the installed Rust/Cargo 1.96.1;
the repository toolchain pin was not changed. Formatting check, workspace Clippy
with `-D warnings`, and `cargo xtask check` all passed. Structural checks cover
48 crates and 262 Rust files; the largest remains 832 physical lines.

All four expanded official oracles (messages/movement, transport, character and
quests) were regenerated against locally supplied source verified byte-for-byte
with immutable official GitHub files; their fixture SHA-256 values were unchanged.
The primitive oracle also ran successfully with new sequence-wrap vectors. Its
counter harness materializes the full C# sequence before slicing boundary values,
so LINQ cannot skip the side-effecting counter advances. The source inventory check
verified 458 entries against official Git blob IDs.

New runtime regressions include Linux paired UDP handshake/loss retry, no output
before cookie proof, reliable delivery, duplicate-account drain, stale completions,
blocked output/shutdown, authentication panic-result retention and cancelled
blocking-password work. DDD worker tests cover bounded job ownership, matching
metadata, stale generations, retry retention and drain accounting. Domain oracles
include 6,338 character/quest scenarios plus movement flag combinations and transport
traces. These are isolated tests, not a playable-stock-client, full gameplay,
whole-session differential or multi-platform qualification.


## BetterACE continuation validation — 2026-10-07

The latest full workspace run passed **308 tests**, with zero failures and nine
external-prerequisite tests ignored in that invocation. The two new actual-DAT
suites were run explicitly and passed: XP/Skill/CharGen decoding, then pure runtime
preparation of all 13 heritages and 38 skills. They verified the pinned portal hash;
no proprietary record bytes were added to fixtures. Other ignored external suites
were not counted as passes for this continuation.

Formatting, workspace Clippy with `-D warnings`, and `cargo xtask check` passed.
The current shared workspace has 50 crates and 320 Rust files; the largest remains
832 lines. The concurrently developed content GUI/pack changes were left intact;
the full workspace numbers include those crates, not only this networking work.

Expanded message and DAT oracles regenerated byte-identically, and the character
oracle regenerated reproducibly including the new training scenarios. Message
fixtures compile 203 full pinned C# sources with 20 additional verified provenance
sources; DAT fixtures compile 33 unchanged sources. The coverage inventory now
verifies 524 source/dependency entries against official Git blobs, with 288 marked
foundation and 236 unsupported. These source statuses do not assert full gameplay.

New runtime evidence covers UDP action → typed session dispatch → simulation-owned
progression → primary XP/trait projection → reliable UDP. Saturated output retains
results and commands while ticks continue. Recoverable exit and failed startup
return character ownership; report-only exit refuses to discard queued progression
or outcomes. Zero-XP actions retain their revision and still produce replies,
while replayed action sequences are rejected. Network-worker replacement cannot
reuse process-local session generations. These are synthetic-world integration
and source-backed codec/domain tests, not playable stock-client qualification.

GitHub repository rename to CrimsonMage/BetterACE and the local origin URL were
verified. Project metadata, agent guidance and host display branding use BetterACE;
crate names, environment variables, wire provenance and `.bace` formats stay stable.


## Whole-world, gameplay and GDLE authority expansion — 2026-10-07

Final workspace checks use the installed complete `+stable` toolchain, verified as
Rust/Cargo **1.96.1**, matching the repository pin. Formatting check, workspace
Clippy with `-D warnings`, workspace tests and `cargo xtask check` all passed.
The workspace run passed **434 tests**, with zero failures and **21 explicitly
ignored external-prerequisite tests**. Ignored tests are not counted as passes.
Architecture validation covers 50 crates and 464 Rust files; largest is 832 lines.

Separate targeted evidence completed during this implementation:

- Complete pinned Patches SQL imported unchanged through disposable MariaDB;
  table counts preserved for all 54 source tables. The aggregate includes 43,913
  weenies, 915,050 other typed source rows, 38,152 landblock indexes and 14,862
  parent-link indexes: **1,011,977 records in one active `.bace` base**.
- Complete derived-index validation passed against that actual pack, including
  membership and completeness. It took 85.31 seconds in a debug tooling run; this
  is an offline acceptance scan, not startup/tick work or a performance claim.
  Reindexing compared every logical source record with the previously accepted
  base before committing a replacement manifest.
- Actual Holtburg region preparation loaded 25 authored instances and one
  encounter from regional indexes without decoding the rest of the world.
  This is content preparation, not an authentic geometry admission or live NPC run.
- Independent compiled ACE/GDLE oracles cover new combat/lifecycle/player-description
  bytes, initial enqueue order/queues, character factory helpers, skill/reward/vendor/
  create-list formulas, door solidity, DAT geometry/motion/animation and scalar BSP
  placement/contact. Network inventory verifies 618 immutable official ACE Git blobs.
- Actual fingerprinted DAT checks decoded 256 sampled EnvCells, all 436 motion
  tables, 72 sampled animations, all 5,935 Setup records and all 772 Environment
  models. All 3,168 environment cells prepared into the GDLE query representation;
  9,504 bounded placement/contact query pairs completed. No proprietary bytes were
  added to fixtures. Full movement response and portal traversal remain unqualified.
- Default PostgreSQL tests use private disposable clusters. New scenarios include
  exact-request creation receipts, fenced nested inventory load, online/offline/item/
  housing saves, atomic transfer/CAS rollback, embedded identity rejection, restart
  fencing and stable IDs. Continuous critical inventory traffic cannot starve due
  routine owned-aggregate saves.
- Connected synthetic tests cover NPC pursuit, animation-hook attacks, death,
  source-selected drops, reserved XP proposals, receipt-gated corpse publication,
  respawn/decay and GDLE-led dynamic door use/occupancy. Reviews added regressions
  for blocked corpse decay, cross-cell home return, reserved IDs and timer limits.

The independent reward oracle caught a real precision mismatch: .NET's float Sum
accumulates in double before converting to float. The implementation was corrected;
fixtures and tolerances were not weakened. Review also found and corrected incomplete
reindex validation and embedded player/house identity mismatches before final checks.

Local development PostgreSQL is running in ignored `.local/postgres`, with no TCP
listener. `.local/server.env` and `.local/server.toml` identify it and the supplied
DATs/pack directory. `content-status` confirms content journal revision 0, **zero SQL
candidate heads**, pack generation 2 and one active `.bace` file. World source rows
were not bulk inserted into PostgreSQL; only accepted manifest metadata is stored.

`serve --config .local/server.toml` successfully inspected the accepted pack and DAT
presence, then returned its expected readiness failure without opening a game socket.
**No stock-client world entry or complete playable shard is claimed.** Remaining work
includes the main service loop, authentic movement/collision response/admission,
full object/private-property projection, native creation supplements, complete NPC
services/magic/treasure, production save/drain/hot-publication composition, paced
mixed-load qualification and Windows/macOS execution.

## Gameplay expansion validation — 2026-10-07

Validation of the shared working-tree snapshot used `cargo +stable` (1.96.1):

- `cargo fmt --all -- --check` passed.
- `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `cargo test --workspace` passed: **631 tests**, zero failures, **22 opt-in
  tests ignored by default**. This run includes concurrent session additions;
  it is not a claim that every change was authored by this subagent team.
- `cargo xtask check` passed: **51 crates, 667 Rust files**, largest 832 lines.
- Seven opt-in supplied-DAT tests passed. Complete accepted-world index validation
  passed separately against the generation-2 manifest (1,011,977 records).
- All 21 PostgreSQL adapter tests passed using disposable private clusters. The
  runtime's five publication/persistence tests also passed, including native
  profile rejection, direct-SQL journal membership, bounded compaction/reopen,
  stale-completion/idle-head rejection and atomic rare/loot/XP rollback/replay.
- Two connected native-PvE regressions passed: frozen mutations/content hashes
  survive retry; rare state advances only with the exact receipt; a second player's
  final blow does not steal the top-damager's rare roll or change its own cursor.
- Independent source evidence includes 27 GDLE cast-control transitions, ACE magic
  serializers/mana/component calculations, DAT spell/component/formula fixtures,
  seven placement vectors, 42 rent vectors and 5,616 native-emote selection vectors.
  The emote oracle exposed a dotless-i comparison bug; the implementation was fixed
  without weakening the expected vectors.
- Independent Python HMAC verification and loot-domain tests passed, including
  interleaved-character isolation, nested selection, mutation bounds, reserved
  rare-item provenance and unchanged output on rejected expansion. The CLI's
  10,000-event synthetic sample completed without accessing any player stream.

Review added job correlation to the pack worker, checked the accepted head before
an idle publication result, retained bounded preparation capacity across cancelled
awaiters, and required an exact matching rare item in the death transaction.
Malformed missing/duplicate/mismatched/mutated/unearned rare proposals now reject.
Housing tests require joint house/payment preflight and reject standalone paid
house confirmation. These receipts are still trusted adapter inputs, not network
requests and not permission to acknowledge an uncertain database commit.

Local migrations through 0011 were applied. `content-status` still reported
journal revision 0, zero SQL candidate heads and **one active disk `.bace` file**
with 1,011,977 records. No synthetic loot or guessed rare policy was published into
that world. The initial opt-in world check used a crate-relative asset path and
failed to find it; the explicit absolute accepted-manifest path then passed.

Full stock-client playability, all magic/NPC service effects, authentic movement
admission/response, main gameplay/save/drain composition, platform qualification
and capacity/performance remain unverified or unimplemented as detailed in
`implementation-status.md`. Passing these checks does not remove the `serve` gate.

### Concurrent-edit qualification

The completed runs above are recorded evidence, not an assertion that an actively
edited shared tree remains unchanged. After this team's handoff, another session
continued adding runtime/session integrations. A subsequent focused test attempt
was blocked by unresolved `skill_device_output`, `decode_skill_device` and
`DispatchedSkillDevice` exports while those files were being written. Earlier
transient attempts similarly encountered an in-progress `dirty.csv` oracle file.
The subagent team's focused suites are complete, but final verification of all
concurrent additions requires a stable shared tree. Those edits were preserved;
no fixture was fabricated, test ignored, or conflicting work reset to obtain a pass.

## Integrated character, crafting and persistence validation — 2026-10-07

The integrating run completed after the transient export/fixture staging noted
above. All four required gates passed using `cargo +stable`: formatting,
workspace/all-target clippy with warnings denied, workspace tests, and
`cargo xtask check`. The final test run passed **652 tests**, with zero failures
and **22 opt-in tests ignored by default**. It includes all **24 PostgreSQL
adapter tests** against disposable private clusters. Architecture checking reports
**51 crates, 673 Rust files**, with the largest at 832 physical lines.

The affected supplied-DAT checks were also explicitly run: character creation/XP/
skill preparation (13 heritages, 38 skills) and bounded taboo-table decoding
(32 categories; 266 first-category patterns). Both passed against the approved
local portal DAT; no DAT content was added to the repository.

Crafting evidence includes 770 compiled official ACE chance vectors, 135 compiled
GDLE salvage vectors, and 1.28 million deterministic draws across 32 independent
character streams and four probability scenarios. The predeclared statistical
bound applies to each stream/scenario; the 33%/38% caps are owner policy, not a
claim of retail RNG equivalence. Skill/specialization evidence includes the
117-row transition and 302-row numeric fixtures. Enchantment restore adds 16
compiled ACE equipped-spell audit cases, alongside wire and Dirty Fighting
source fixtures.

Final integration regressions cover authenticated confirmation types 2/5/6,
queue pressure, exact durable receipts, reservation release rejection, current
versus base skill modifiers and expiry, player supplement composition, missing UI
owner rejection, and lazy equipment-set preparation. An unrelated carried set
item no longer blocks login; an applicable permanent effect still requires its
set assets. `git diff --check` also passed.

These results validate the implemented subsystem/adapter paths. Unsupported
recipe scripts/result-creation families, complete healer/missile action owners,
full stock-client orchestration and platform/performance qualification remain
explicitly documented in the subsystem READMEs and `implementation-status.md`.

## ACE generator integration validation — 2026-10-07

All four required gates passed using `cargo +stable`: workspace formatting,
workspace/all-target clippy with warnings denied, workspace tests, and
`cargo xtask check`. The final workspace run passed **891 tests**, with zero
failures and **31 opt-in tests ignored by default**. Architecture checking reports
**51 crates, 1,004 Rust files**, with the largest at 970 physical lines.
The run includes **27 PostgreSQL adapter tests** using disposable private clusters.
`git diff --check` passed. Earlier integration failures were fixed and the whole
workspace was rerun; no failing test was disabled or ignored to obtain this result.

The supplied-DAT run passed all seven generator admission and regional geometry
checks: native creatures, complete region encounters/building filtering, terrain,
Holtburg indoor/outdoor geometry, and human attack/cast motion chains. It used the
same fingerprint-verified portal/cell archives recorded above; no proprietary
assets were added to the repository.

Independent evidence includes 10,703 original C# table/enum rows, 120 creature
equipment cases, source death-drop filters, 40 equipped-spell routing cases and
28 NPC missile range/speed vectors. The spawning and loot oracle directories
retain the pin, extraction recipe and source hashes for selection, status,
placement, mutations, spells and special item families.

Integration regressions cover exact multi-item admission, missing-asset refusal,
nested lifecycle progress under saturated queues, retained vendor contributions,
permanent item-enchantment delay/reservations, and NPC projectile impact without
ammunition consumption. Death saves preserve complete item properties and nested
container lanes while overlaying accepted inventory quantities and ownership.
PostgreSQL regressions exercise first acquisition and durable world retirement,
including stale-revision atomic rollback and exact replay after epoch restart.
Recovery classification holds complete generator-linked world trees rather than
restoring stale remnants alongside fresh populations. Uncertain save replies
retain the immutable operation and reservations until exact resolution.

These checks qualify the implemented owners and adapters. Production bootstrap
must connect recovery retirement before generator initialization; full stock-client
service composition, all combat aura consumers, periodic/proc equipped effects,
platform qualification and representative capacity/performance remain gated.
The reviewed stash was preserved; its generator changes were already represented
or superseded in the current tree.

## Real UDP world-entry replay — 2026-10-08

The opt-in `native_two_player_visibility_save_and_reconnect` runtime test passed
against a private 1,011,980-record native world pack, fingerprint-approved DATs,
and disposable PostgreSQL. Both clients authenticated over UDP, created durable
characters, entered the same world region, and received reciprocal reliable
ObjectCreate visibility. Character logoff durably saved a UI option and produced
an observer ObjectDelete; a real UDP disconnect, fresh authentication and second
entry restored that option and advanced the login receipt. The replay took
115.78 seconds, reported no degraded runtime polls, and observed no held
generator at first entry. The one-player real UDP entry replay also passed twice.

Pinned ACE `Player.InitPhysicsObj` admits a loading player in a collision-ignoring
pink bubble until `OnTeleportComplete`. The world owner now permits that initial
dynamic overlap while retaining DAT static placement and floor checks. Focused
world regressions cover shared-spawn admission, ordinary insertion and static-wall
rejection, and loading-player floor settling. The generated-inventory suite
passed 25/25, including the pinned tutorial chest's three contained potion
profiles; it added structured rejection diagnostics without changing spawn
policy. These server-side tests do not qualify an unmodified stock client or
platform-specific deployment.

## Authenticated mixed gameplay load

The paced load harness starts an isolated game runtime with a disposable SQLite
database, an accepted world pack and approved DATs. Scripted peers authenticate,
negotiate DAT versions and create characters over loopback UDP. Each peer
keeps a bounded cache of sent datagrams for server-requested retransmission
and evicts acknowledged sequences. During a same-session logoff or reentry,
the UDP fixture sends sequenced TimeSync at the four-second retail interval
documented by pinned ACE `NetworkSession::ProcessOptionalHeaders`. This gives
the server a later sequence for detecting a lost selection packet while each
application message is still offered once. The default
setup finishes authentication and DAT negotiation for each wave of 20 before
creating and entering characters in that wave. Set
`BACE_STRESS_OVERLAP_ADMISSION=1` to exercise overlapping authentication,
creation and entry. In either mode, losing an authenticated session fails the
run. The initial 100-peer overlapped run stopped during authentication with 39
active characters and one session timeout. The measured gameplay interval had
yet to start.

Set `BACE_STRESS_LIFECYCLE_WAKE=1` to service one retained lifecycle I/O
completion between paced turns, as the standalone host does. The default
manual mode serves as the comparison with earlier mixed runs. Both modes keep
the same gameplay action pacing.

Each cohort starts in an Academy landblock at a geometry-validated fixture
pose. During the measured phase, peers walk, move items into packs, equip and
stow starter wands, engage Sparring Golems, or log off to character selection
and reenter on the same session. The combat cohort uses the 200 Strength
profile verified in the private retail trial and fights native monsters with
their authored loot. Runs above 100 players assign combat peers across native
Academy generator placements with geometry-validated positions and clear
sight to their assigned monsters. The harness uses the validated 100-player
anchors for unfilled positions and reports the number of fallbacks. It reports
movement requests, originator position updates and independently observed
motion and position changes, deduplicated by actor and wire sequence. It also
reports offered inventory actions and their outcomes, attack and retaliation
events, distinct attacked targets, and character reentries. Inventory receipt
and relog p95 values are upper bounds rounded to 10 ms. The driver starts up
to four simultaneous
relogs per 100 configured peers and reports the wait for peers eligible to
relog, separately from the time between logoff and reentry. A bounded
verification task checks the SQLite corpse and contained item rows while the
driver continues feeding gameplay.
After draining pending actions, the harness verifies final SQLite item
positions and Offline ownership leases. A stalled relog stops new offers at
the existing deadline and fails the run after a bounded attempt to quiesce
and verify durable state. Periodic retained inbox and outbound queue peaks
help attribute stalls.

```sh
BACE_DAT_DIRECTORY=/path/to/approved/dats \
BACE_WORLD_MANIFEST=/path/to/accepted.manifest \
BACE_STRESS_PLAYERS=100 BACE_STRESS_SECONDS=600 RUST_MIN_STACK=16777216 \
cargo test --release -p bace-runtime --lib \
  game_runtime::tests::entered::mixed_load::authenticated_mixed_gameplay_load \
  -- --ignored --exact --nocapture
```

The in-process harness supplies gameplay and request-timing evidence. Resource
measurements use a standalone game process and its database, with the UDP driver
in a separate process. SQLite runs inside BetterACE. ACE totals include its
MariaDB server. On Linux, anonymous, file-backed, and shared RSS are reported
separately. PSS plus proportional swap is used to compare total memory backing
when the system evicts pages. The shutdown report includes both startup and load ticks, maximum
time since the earliest unsaved change, and counts of completed and failed saves.
The periodic report also traces the peak ages of
uncaptured mutation notices, retained ages, frozen dirty rows and pending
captures. Each includes its synthetic actor, object and wait state at the
sample. The elapsed workload time excludes startup and shutdown. Loopback
results describe this workload on this host.

The first 250-player run to enter all characters staged them in 150.9 seconds
and ran for 60 seconds in 19 landblocks. It recorded 277 melee responses, 117
retaliation events and five durably verified corpses with loot. Of 67 inventory
requests sent, 47 had terminal receipts by the end of the gameplay window and
63 took longer than the 12-second deadline. Twelve of 24 relogs completed
before the window ended. A logoff timeout stopped the test during the action
drain, before Offline lease verification. This run used the earlier shared
network event queue and reported originating-client position updates only.

With independent network completion delivery and the larger snapshot batch,
250 players entered in 48.3 seconds. Across the 60-second gameplay window and
action drain, all 44 logoff requests completed same-session reentry and all
75 inventory requests received an outcome. Sixty-three inventory responses
exceeded the 12-second deadline. Other clients witnessed position changes for
all 62 movement peers. Nine corpses and contained loot rows were verified
in SQLite, including two corpses seen on the wire. The durable shutdown
logged 250 of 251 Offline transitions before a character operation held the
last detach past the deadline. This run preceded the fixture's outgoing
datagram replay and the new character reservation diagnostics.

A subsequent run with outgoing datagram replay staged 250 players in 35.2
seconds, including 5.1 seconds of account authentication and DAT negotiation
across all waves and 5.2 seconds of fixture account and character setup writes.
All 82 inventory requests received terminal outcomes, with 63 past the
deadline. The transport replayed 43,072 requested datagrams with every
requested sequence available. It timed out one active client during the
action drain. Shutdown still verified 251 Offline leases and 46 exact item
placements, with no failed saves. Simulation missed 574 fixed-step deadlines
over 4,237 ticks. The stage remained below acceptance for the next player tier.

The indexed-collision candidate with eight entry slots and a separate bounded
creation lane staged all 250 players in 29.8 seconds. It resolved 133 item
requests with 113 acceptances and 20 rejections. Item receipt p95 fell from
42.7 to 30.3 seconds, with 63 requests past the 12-second deadline. All 62
movement peers had witnessed position changes. One reentry expired before
selection reached the runtime handler. The run verified 251 Offline leases
and 48 exact item placements, with one routine SQLite busy failure observed
before successful shutdown. The simulation missed 470 fixed-step deadlines
over 4,529 ticks. The transitional TimeSync change was added after this run.

## Matched 100-client lifecycle comparison

On 2026-12-31, the same synthetic UDP driver exercised 100 preseeded characters
on BetterACE and official ACE `47edade3bd3f6044b676d4eb877c4965c7eda62b`. Both
used the approved DATs, the same Academy positions, a 60-second steady interval,
and a two-core CPU quota on the same Linux i7-14700F host with 31.3 GiB of RAM.
The ACE totals include MariaDB. BetterACE used its standalone release build
from before the canonical GUID changes. Client-driver processes are excluded
from the CPU and memory totals.

| Metric | BetterACE | ACE and MariaDB |
| --- | ---: | ---: |
| Time until all 100 clients entered the world | 46.70 s | 4.07 s |
| Entry latency across initial entries and relogs, p95 | 4,575 ms | 6,047 ms |
| Ping latency, p95 | 14 ms | 13 ms |
| Ping receipts | 2,618 | 2,727 |
| Completed relogs | 67 | 40 |
| Average / peak sampled CPU, cores | 0.59 / 0.74 | 0.41 / 1.77 |
| Average / peak resident memory | 126 / 139 MiB | 551 / 776 MiB |
| Average / peak swap | 392 / 408 MiB | 528 / 869 MiB |

This workload covers character entry, ping and same-connection relog. The
separate mixed gameplay harness supplies movement, combat, loot and inventory
traffic.

After bounding admission and snapshot batches at four, a second 100-client
BetterACE run under the same CPU quota completed 72 relogs. Across all entries,
the median admission stage dropped from 500 ms to 352 ms and the median snapshot
stage from 285 ms to 182 ms. The full warmup increased from 46.70 s to 102.94 s.
That run included a 21.47 s region admission and Online lease waits up to
13.35 s. Average CPU and resident memory were 0.64 cores and 151 MiB. These
measurements precede the change that carries the original committed Online
receipt through entry and removes a second SQLite transaction.

The next 100-client run, with the committed Online receipt carried straight
through entry, reached the world in 36.76 s. It completed 67 relogs and had
13 ms p95 ping and 4,333 ms p95 entry latency. It averaged 0.60 cores and
127 MiB resident memory. Time to admit all 100 and average CPU still trailed the
ACE baseline above. This run precedes the later visibility and early ingress work.

The lifecycle driver also accepts `BACE_COMPARE_RELOG_INTERVAL_MS=3000` to
offer one relog every three seconds to a rotating cohort, independent of how
fast the previous relog finished. Compare CPU, memory, and latency at equal
offered activity using this mode. The driver reports offered and completed
relogs so backpressure or missed opportunities stay visible. The default mode
retains the four-in-flight workload for comparing achieved relog throughput.

A fixed-schedule run pinned both server slices to the same two physical cores
and ran the driver on a separate core. Both servers completed all 19 offered
relogs. BetterACE and ACE respectively averaged 0.51 and 0.28 CPU cores, and
187 and 764 MiB resident memory. Their ping p95 values were 13 and 7 ms. Entry
p95 was 3.49 and 6.08 s. Time to complete initial admission was 31.18 and 3.01 s.
The BetterACE build included bounded visibility caching and the early ingress
wakeup. Later SQLite, transport flush and preload scheduling changes require a
new matched run.

The next matched release run used the same fixed relog schedule and CPU pinning.
BetterACE included the retained login waker, guarded SQLite login queries,
early packet flushing and priority preload scheduling. Both servers completed
19 of 19 relogs. CPU and memory below are sampled within the 60-second workload.

| Metric | BetterACE | ACE and MariaDB |
| --- | ---: | ---: |
| Time until all 100 clients entered the world | 13.87 s | 2.68 s |
| Entry latency, p95 | 3,073 ms | 6,024 ms |
| Ping latency, p95 | 7 ms | 7 ms |
| Average / peak sampled CPU, cores | 0.33 / 0.44 | 0.20 / 0.22 |
| Average / peak resident memory | 569 / 572 MiB | 842 / 912 MiB |
| Average swap | 0 MiB | 749 MiB |

The initial-entry timer ends on the retail entry bundle. Pinned ACE calls
`PlayerEnterWorld` before `LandblockManager.AddObject`, while BetterACE checks
region, body, Online lease and settled snapshot before publishing the bundle.
A comparison of authoritative readiness also needs an accepted post-entry
movement or interaction on each server. [Pinned ACE world admission](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/Managers/WorldManager.cs#L220-L224)

## Standalone BetterACE memory comparison

Two release builds ran the same 100-client lifecycle workload for 60 seconds
against identical copies of the synthetic SQLite seed, with the game process
pinned to the same two physical cores. Both completed all 19 scheduled relogs.
Both samples cover BetterACE plus SQLite. The headless clients ran separately.

| Metric | Earlier release | Updated release |
| --- | ---: | ---: |
| Mean proportional memory including swap | 567 MiB | 487 MiB |
| Peak proportional memory including swap | 574 MiB | 490 MiB |
| Mean RSS | 571 MiB | 381 MiB |
| Mean process swap | 0 MiB | 108 MiB |
| Mean CPU, cores | 0.38 | 0.36 |
| Storage bytes read during sampling | 1.54 MiB | 6.17 MiB |
| Storage bytes written during sampling | 5.13 MiB | 5.30 MiB |
| Sampled threads / open file descriptors | 19 / 37 | 19 / 37 |
| Time until all 100 clients entered | 38.80 s | 17.79 s |
| Entry latency, p95 | 4,002 ms | 3,155 ms |
| Ping latency, p95 | 7 ms | 7 ms |

The updated release includes shared loot and spell tables, decoded-animation
cache accounting, and smaller on-demand visibility buffers, along with the
entry and inventory work integrated since the earlier build. Proportional memory
including swap fell by 80 MiB, or 14 percent. The measured reduction covers
the integrated build during lifecycle traffic. Storage counters cover the game
process, including SQLite and asset reads, over about 58 seconds of sampled
steady traffic. Linux accounts actual storage I/O in these counters, so page
cache residency affects the read total.

All 100 leases returned Offline in the updated case. The subsequent standalone
shutdown held for an unresolved simulation owner. A later 100-client replay
reproduced the hold after all leases returned Offline and identified two
retained region unload notices. The older resource-test server was force-stopped
after a verified backup of its isolated SQLite store.

The region owner now keeps each epoch pending during shutdown until its exact
unload notice arrives. An approved Academy regression and a standalone replay
verified the fix. The replay logged 104 entries across 100 characters, including
four relogs. Normal SIGINT saved all 100 Offline, released both UDP sockets, and
exited with status 0. A separate read-only SQLite check confirmed the leases and
passed `quick_check`.

## Staged 100-client mixed workload

An approved-DAT run on 2026-12-31 created 100 synthetic characters over UDP and
entered all of them across 12 seeded regions. Staged authentication, creation,
and entry took 91.41 seconds. Over the following 60 seconds all 25 movement
clients eventually received position changes, 66 relogs finished, and two
corpses had wire and SQLite loot evidence. All 70 offered relogs completed
during the final drain. All 113 sent inventory requests eventually received
their terminal receipts, including 20 that took longer than 12 seconds. The
oldest unsaved change reached 59.63 seconds during the measured interval.

The run ended after all character leases returned Offline, then failed final
item verification because the harness read
the row as V4 instead of V5. The observed equipment queue delays and late
position updates require a fresh gameplay run on the corrected build.

The corrected release repeated the 100-client workload. All 25 movers received
position updates within 15 seconds and received 124 displacements in the measured
minute, up from 38. Of 246 inventory requests, 241 succeeded and five returned
explicit stale-snapshot errors. Three responses took more than 12 seconds.
All 75 offered relogs completed by the end of the drain. Four corpses and their
loot were observed and persisted, and final SQLite verification confirmed the
expected item destinations and 101 Offline leases. The oldest unsaved change
reached 19.51 seconds. The run still failed its save acceptance check with one
worker failure. The worker error was not captured by that build.

The next instrumented release completed 1,291 routine and 239 valuable saves
with zero reported failures. It completed 74 relogs, verified 101 Offline
leases, and observed all 237 inventory responses, including four explicit
rejections. Ten responses exceeded 12 seconds. The oldest unsaved change
reached 18.47 seconds.

The first optimized 250-client attempt entered 237 trial characters plus the
control before admission reached the 4,096-entry magic-registry ceiling. Each
loaded starter item requires a registry. Hosted limits now budget registry
residency alongside the bounded inventory rows. The scale test exercises
14,000 registered starter items across 1,000 synthetic graphs. Standalone
resource results above 100 clients remain pending.

The release rerun admitted all 250 trial characters across 19 regions and
assigned 63 distinct authored combat encounters. Five corpses and their loot
persisted. During the 60-second window 41 of 67 item requests succeeded, six
were rejected and 20 remained outstanding. Twelve of 24 requested relogs
completed during that window. No displacement reached a movement client's own
connection. The drain timed out on a LogOff before it could verify every
character Offline. All 1,070 submitted routine saves completed, with at most
80 ms from worker submission to start. The oldest dirty state reached 86.54 s
and the oldest outstanding capture 11.91 s. These are gameplay and durability
observations from the in-process harness. The run failed its 250-player gate.

A subsequent 250-player release run completed fresh provisioning and entry in
48.31 s, down from 150.92 s. That number covers 13 waves of account creation,
authentication, DAT negotiation, character creation, fixture pose seeding and
entry. From the first instrumented server entry phase to Entered, the p95 was
0.85 s. Player selection queue time precedes that phase. The separate standalone
100-player result below uses existing characters on both servers.

The later action drain resolved all 44 offered relogs and all 75 sent item
requests. Sixty-one items succeeded, 14 were rejected, and 63 terminal receipts
missed the 12-second deadline. Other clients witnessed all 62 movement actors.
Nine corpses and their loot persisted. Final disconnect saved 250 of 251
characters to Offline, including the control character. One combat participant
remained reserved by a character operation through the shutdown deadline.
Retained ingress reached its 1,024-message capacity. Scale escalation remains
blocked by the item delay and that final ownership fence.

Logout now gives a blocked character operation one adapter turn to reserve
persistence before retrying detach. An approved-DAT regression verifies this
against a real simulation detach rejection and then completes ordinary logout
with the SQLite lease Offline. An already reserved critical operation is a
normal wait for logout.

The next release added exact client datagram retransmission to the UDP fixture
and widened independent inventory admission. Fresh setup and entry took 35.20 s.
Account provisioning took 0.77 s, authentication and DAT negotiation 5.11 s,
and fixture SQLite pose seeding 4.47 s across all waves. The per-character p95
was 1.30 s for the create reply and 1.77 s from selection to Entered. The
simulator missed 574 fixed-step deadlines in 4,237 ticks, with a 459 ms maximum
tick. Retained ingress reached 1,024 messages. A transport timeout ended one
active session and failed the workload. Shutdown subsequently saved all 251
characters Offline, verified 46 item placements, and reported zero save failures
across 2,003 routine and 75 valuable saves. The release replay introduced a
separate authenticated concurrent test plan with preseeded players for direct
server and database measurements.

The next 250-player release used cell-indexed dynamic collision and eight
loading slots. Fresh setup and entry took 29.76 s. All 133 sent inventory
requests received a terminal result, with 113 accepted and 20 rejected.
Receipt p95 fell from 42.68 s to 30.25 s, and 63 still crossed the 12-second
deadline. Other clients witnessed all 62 movement actors, and four corpses
persisted. The simulator missed 470 of 4,529 scheduled steps and recorded a
340 ms maximum tick. A reentry timed out in the action drain and the retained
ingress limit of 1,024 messages was reached. All 251 characters subsequently
saved Offline, with 48 verified item placements. The writer reported one
routine `SQLITE_BUSY` attempt with known commit status and later completed the
durable drain. The 250 mixed gate still failed.

A separate four-client standalone release smoke recorded movement from a witness,
retaliation and a kill, corpse open and token transfer, two carried item moves,
and a same-connection roster return and reentry. All four leases returned
Offline. The SQLite read after normal LogOff confirmed both the wand and token
owners. An approved-asset UDP replay separately sends melee immediately after
closing a looted corpse and verifies the exact inventory receipt and Offline
lease. The replay guards the retained inventory-return callback when a newer
stance motion is appended.

## Standalone 100-client mixed workload

Two standalone release servers ran the same 45-second offer schedule from
separate synthetic seeds matched on character identity, starting pose and
Strength. Each server used the same two pinned physical cores. The driver ran
on another core outside the process sample. Pinned ACE includes MariaDB. SQLite
is included in the BetterACE process. Other host services stayed running in
both windows.

| Metric | BetterACE and SQLite | ACE and MariaDB |
| --- | ---: | ---: |
| Mean / peak CPU, cores | 0.66 / 0.79 | 0.30 / 0.77 |
| Mean / peak proportional memory including swap | 458 / 479 MiB | 910 / 932 MiB |
| Mean / peak RSS | 172 / 301 MiB | 818 / 858 MiB |
| Mean process swap | 288 MiB | 104 MiB |
| Storage read / written during sampling | 120.50 / 12.65 MiB | 3.38 / 0.09 MiB |

MariaDB alone averaged 0.003 CPU cores and 148 MiB of proportional memory
including swap. The storage counters include asset I/O and depend on kernel
cache residency. The BetterACE executable was
`55dbefcaf13c714c913cb3c97ba7a8026bbd10f3e4a516eadb0e1ccd8c60f16f`.

Both endpoints received 2,248 movement state requests and 1,162 autonomous
position updates. BetterACE issued receipts for 63 of 63 carried moves and
completed 25 of 25 in-window relogs, then returned all 100 characters Offline.
After roster negotiation, entry took 9.01 s on BetterACE and 7.00 s on ACE under
the same four-at-a-time selection schedule.
SQLite confirmed 25 final wand owners and both looted token owners. The workload
observed three combat targets and two loot transfers on BetterACE, versus 18
targets and nine transfers on ACE. MariaDB confirmed all nine token owners.
ACE exhausted the driver's four-at-a-time, 120-second final roster-return
budget after the measured window. The figures compare the observed windows,
with different completed combat workloads.

Movement also uses a different authority contract. Pinned ACE forwards
`AutonomousPosition` to `SetRequestedLocation`. `UpdatePlayerPosition` checks
the requested position and runs its physics update before installing that
position. BetterACE uses accepted body state and authored collision to advance
position, velocity and ground contact. The authenticated retail client's yaw
can steer manual motion. The locomotion tests cover continuous run-and-turn,
preserving accepted body coordinates across position reports, and server-derived
jump and fall outcomes. The mixed benchmark reports aggregate CPU across both
authority contracts and their observed workloads. [Pinned ACE position update](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player_Tick.cs#L411-L522)

## Dirty-save coordinator microbenchmark

A separate single-core measurement of the dirty-save coordinator exercised
2,000 polls with 14,000 resident rows and 160 identical save receipts per trial.
Across ten alternating trials, the previous full scans took a median of 312 ms
and the deadline index took 0.22 ms. This covers save scheduling in isolation.

## Concurrent preseeded world-entry workload

Run the same release driver against isolated BetterACE and pinned ACE shards
with 250 synthetic characters already created and seeded with the same positions
and starting attributes. The driver finishes authentication and waits until all
250 clients have received the world-ready response. It then offers the 250
character selections together. It reports roster time, world-ready time,
selection latency and the final initial entry time separately. The steady window
requires 250 in-world ping responders before normal LogOff. Run the two shards
in sequence on the same CPU affinity and sample only the game and its database.
The pinned ACE source also has a shard database exercise and a server performance
monitor. [ACE database performance exercise](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/Command/Handlers/Processors/DatabasePerfTest.cs) [ACE performance monitor](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/Managers/ServerPerformanceMonitor.cs)

```sh
BACE_COMPARE_ADDRESS=127.0.0.1:9141 BACE_COMPARE_PLAYERS=250 \
BACE_COMPARE_INITIAL_SELECTION_BURST=1 RUST_MIN_STACK=16777216 \
cargo test --release -p bace-runtime --lib \
  game_runtime::tests::entered::comparison::mixed::compare_preseeded_initial_entry_over_udp \
  -- --ignored --exact --nocapture
```

The separate `compare_mixed_retail_gameplay_over_udp` test uses bounded entry
waves and measures world occupancy before relog traffic starts. Scaled mixed
cases use `BACE_COMPARE_ENCOUNTER_PLAN` to give the combat peers distinct
authored encounters in the matching server seeds.

The matched 250-character release run used BetterACE executable
`1b8a8892ecc294b93fc29f09e3940b6b46598840978afa7e84037f9ec15ff1b3` and
official ACE at the pin above. Separate stores matched all roster identities,
cells, coordinates and Strength values. Each measured server window used
physical cores 20 and 21 with a two-core quota. A separate core ran the UDP
driver. A background Cargo job observed during the ACE leg had finished by the
BetterACE leg. Each server confirmed 250 fresh ping responses in about two
seconds and maintained 250 in-world characters for the 15-second steady window.

| Metric | BetterACE and SQLite | ACE and MariaDB |
| --- | ---: | ---: |
| Authentication and rosters | 6.72 s | 10.59 s |
| Last selection to all 250 entry receipts | 28.29 s | 15.95 s |
| Per-character selection to entry, p95 | 26.75 s | 15.40 s |
| Mean CPU during selection window, cores | 0.84 | 1.55 |
| Steady mean / peak CPU, cores | 0.79 / 1.07 | 0.23 / 0.26 |
| Steady mean / peak proportional memory including swap | 569 / 569 MiB | 1,299 / 1,321 MiB |
| Steady mean RSS | 291 MiB | 788 MiB |
| Steady storage read / written | 5.97 / 5.21 MiB | 22.17 / 0.00 MiB |
| Normal LogOff drain, 250 of 250 | 33.98 s | 126.93 s |

MariaDB alone averaged 304 MiB of proportional memory including swap in the
steady interval and 0.21 CPU cores during selection. SQLite independently
verified all 250 BetterACE characters Offline. The BetterACE process held
shutdown after SIGINT with two retained contained-item generator operations.
Both operations belonged to authored tutorial chests. The contained-item fix
validates the exact destination hierarchy rather than the entire resident
inventory and preserves cached burden invalidation. The generated-inventory
suite passed 26 cases, including a 4,097-row unrelated inventory and a rejected
occupied slot followed by exact reuse in a free slot. A standalone replay is
required to verify the shutdown result at this scale.

The BetterACE server trace held at most four loading characters. The p95 delay
from the first Metadata start
to each character's Metadata start was 25.12 s. From each character's own
Metadata start until Entered, the p95 was 1.25 s. The run measured the entry
burst and steady pings. Mixed concurrency has its own acceptance gate.

The updated standalone BetterACE release, executable
`f1e8f4bc82637cb34d7411afbe9727e936baa2dd51ce9b50b9b3406f9e82329c`, used
the eight-loading-slot configuration. On the same 250-character seed plan,
the last selection to all entry receipts took 16.99 s, with a 15.62 s
per-character p95. Authentication and rosters took 8.61 s. All 250 responded
to fresh pings and stayed in-world for 15 seconds. The server process including
SQLite averaged 0.88 CPU cores, 568 MiB of proportional memory including swap,
and 482 MiB resident memory in that window. The earlier isolated process remained
held on the same CPU affinity and consumed about 0.05 cores during the precheck.
The new normal LogOff drain saved all 250 Offline in 46.86 s. SIGINT then
exited cleanly in 3.83 s, both UDP sockets closed, and a read-only SQLite check
verified the Offline leases and passed `quick_check`.

## Standalone steady CPU attribution

A separate 100-player BetterACE diagnostic used the same release executable
`f1e8f4bc82637cb34d7411afbe9727e936baa2dd51ce9b50b9b3406f9e82329c`.
It held all 100 preseeded characters in-world, collected 100 fresh ping replies,
and finished normal LogOff and SIGINT. Sampling included only the server
process during the 15.013-second steady window. User-space recording retained
779 weighted samples, including 625 on the simulation thread, with zero losses.

Physics and collision accounted for 46.1% of the simulation-thread samples
and 37.0% of sampled server CPU, equivalent to about 0.20 CPU cores in that
window. BSP, polygon and sweep queries accounted for 36.0% of simulation CPU.
Door occupancy checks accounted for 6.2%, and dynamic collider indexing and
refresh for 3.2%. Generator inventory eligibility checks accounted for another
24.8% of simulation CPU. The matched 250-player resource figures and this
100-player server call-stack profile are separate measurements.

### 250-player mixed run after generator recovery

The pinned release runtime test executable with SHA-256
`3e1a948f1d82e4fbc3108b9a23ee9bc9d120b4c711b8ff67977bdc2c23b3511b`
admitted all 250 with the existing staged new-character workflow in 23.925
seconds. It completed 84 same-session relogs and resolved all 235 item requests
with 218 accepts and 17 explicit rejects. Other clients witnessed all 62
movement peers. Eight distinct targets were attacked, and three visible corpses
had verified durable loot. All 251 leases, including the control, saved Offline.
The run reported zero generator faults and zero failed saves.

Item receipt p95 was 20.090 seconds and 63 requests exceeded the 12-second
acceptance threshold. The strict workload therefore failed. There were 108
missed deadlines in 4,853 simulation ticks, with a maximum tick duration of
328.713 ms. This was the functional harness with ambient compilation. CPU and
RAM were excluded from its results.

For the 166 carried-item actions with stage timings, p95 from gameplay dispatch
to response enqueue was 7.023 seconds. The carried lane queue took 4.189 seconds
at p95, the durable-save phase took 121 ms, and response enqueue took 9 ms. Nine
carried requests reached the gameplay handler after all carried peers had
stopped offering item requests on deadline. Those requests had already waited
past the deadline before gameplay dispatch. The existing trace cannot split
transport receipt from retained ingress scheduling for those requests.

### Initial 500-player entry attempts

The first attempt used the same release executable and CPU placement as the
clean 250-player entry trial. All 500 preseeded characters authenticated and
received their rosters in 19.25 seconds. The game socket recorded 24 receive
drops during the burst of readiness requests. It sent 476 readiness replies,
and the driver held character selection at its all-ready barrier. The private
database verified all 500 leases Offline after the game exited normally.

The bounded retry offered up to 20 concurrent entries. With zero socket drops,
it entered 292 characters and then filled all eight loading slots with
capacity rejections. Each starter character held 14 item-progression metadata
rows. The old 4,096-row limit could hold 4,088 rows for 292 players, and the next
admission needed 4,102. The 292 admitted players saved Offline during shutdown.
Eight rejected Loading leases remained in the old private process. Both trials
ended before a valid 500-player steady resource sample.

The updated hosted kernel gives item-progression metadata the bounded inventory
row budget and retains a separate 4,096-entry event queue. The updated burst
driver uses the existing four-second authenticated time sync to expose missing
transition packets to the retransmit cache. The all-ready barrier and burst
selection are still required for a passing strict trial.

The capacity-fixed release with SHA-256
`dcd340184b8471863ade610c0cb2d93dc3fd8a8f3d2929dc3f21d2d9ec20e1a8`
accepted all 500 selections with the same 20-entry offer window and zero
kernel drops. It entered 499 players. The last absent player's exact lease was
already Loading when SQLite returned code 5 before the runtime could publish
`character_loaded`. All 499 entered players saved Offline on shutdown. The
sampler observed entry and stall peaks of 1.542 CPU cores, 513.688 MiB RSS and
695.116 MiB PSS plus proportional swap. The gate never opened its all-500
steady-state window.

The next login build reads the plussed display flag through one coherent,
lease-fenced SELECT. The previous read opened a second writer transaction
after the Loading lease had already been claimed. Login also retries typed,
known-uncommitted SQLite contention on the original lease with two bounded
delays. An uncertain commit remains with the existing lifecycle resolution path.

### Completed 500-player strict entry run

The login-fixed release `33f8bfeec03704380a52ca6b74b2ea3874b9d4d7d84a989419f597670fe4b4b8`
and corrected driver `0554035cc565df04c6359e2563a0837c391c823a28c6587815a90cbcc8e5e685`
completed the 500-player strict run. All preseeded rosters arrived in 20.121
seconds. Readiness recovered from the socket drops in 4.278 seconds. The
selection offer span was 3 ms, and everyone entered within 28.313 seconds
after the last selection. Per-character selection-to-entry p95 was 26.717
seconds. All 500 answered fresh pings within 2.014 seconds and remained
in-world for 15 seconds. The driver replayed 336 retained datagrams and
reported zero unavailable retransmissions.

During the steady window, the game process including SQLite averaged 0.757
CPU cores, 567.283 MiB RSS and 658.418 MiB PSS plus proportional swap. Peaks
were 0.798 cores, 572.840 MiB RSS and 663.619 MiB PSS plus proportional swap.
The game's process I/O increased by 20,316,160 read bytes and 9,510,912 written
bytes. Headless clients were excluded. The run used the same CPU placement
as the 250-player comparison, with ambient builds and the older held test
process recorded by the controller. It offered entry and pings.

All 500 normal character logoffs completed in 57.618 seconds. The game then
exited with status zero after SIGINT and closed both private sockets. SQLite
passed `quick_check` and all 500 leases were Offline.

The matched official ACE run used the pinned ACE build, the same 500 seeded
identities, attributes and poses, and the same game/database CPU pair. ACE
authenticated the roster in 25.975 seconds and entered all 500 in 36.717
seconds after the selection burst. Entry p95 was 35.206 seconds. All 500
answered fresh pings in 2.006 seconds and stayed in-world throughout the
15-second steady window. ACE and MariaDB averaged 0.418 CPU cores,
1,373.454 MiB RSS and 1,368.483 MiB PSS plus proportional swap. Their
sampled peaks were 0.438 cores, 1,383.078 MiB RSS and 1,374.085 MiB PSS plus
proportional swap. All 500 ordinary logoffs completed in 150.532 seconds.

### 1,000-player strict entry and steady occupancy

The release `0bb20798921fd6df0f204b46ba35f095d3d8db1e2a603f9ec93f2164dfcef1cd`
used the same strict driver and CPU placement. The 1,000 existing-character
rosters arrived in 37.513 seconds, and the readiness barrier took 4.321 seconds.
Selections spanned 10 ms. All 1,000 entered 340.341 seconds after the final
selection, with a 49.481-second per-character median and a 300.472-second p95.
All 1,000 answered fresh pings in 2.041 seconds and were in-world together for
the entire 15-second steady window.

The game process including SQLite averaged 1.318 CPU cores, 670.766 MiB RSS
and 877.865 MiB PSS plus proportional swap. Peaks were 1.407 cores,
678.172 MiB RSS and 878.271 MiB PSS plus proportional swap. Storage counters
increased by 31,883,264 read bytes and 2,920,448 written bytes during the
sample. After those samples completed, the 1,000-player run reached its normal
LogOff deadline with 31 roster returns in 200 seconds. The isolated process
stayed alive to drain saves. After measurement it moved from CPUs 20/21 to
CPUs 16/17 so the matched ACE runs could use the original benchmark CPUs.
For the 31 successful LogOffs the median server-side delay from receipt to
durable Offline was 126.650 seconds. In a separate post-measurement drain
profile, dirty-age lookup accounted for 23.80% of sampled CPU and save
submission accounted for 12.03% as a sampled leaf. This diagnostic is separate
from the steady resource window.

Official ACE also held 1,000 players in-world throughout the 15-second window.
All preseeded rosters arrived in 36.631 seconds. The readiness barrier took
8.280 seconds, and all players entered in 63.586 seconds after the selection
burst. Selection-to-entry p50 was 34.942 seconds and p95 was 60.903 seconds.
All 1,000 answered fresh pings in 2.004 seconds. ACE and MariaDB averaged
0.678 CPU cores, 1,751.421 MiB RSS and 1,812.495 MiB PSS plus proportional
swap. Peaks were 1.136 cores, 1,751.449 MiB RSS and 1,812.521 MiB PSS plus
proportional swap. All 1,000 ordinary logoffs completed in 150.564 seconds.

## Authored switches and monster behavior

The approved-DAT UDP replays opened the prison door `0x7015700a` with lever
`0x70157009`, and the dungeon door `0x701f3030` with button `0x701f3031`.
Each verified exactly one successful `UseDone`, the target door's observer
motion, and the accepted animation hook that changed collision. Both isolated
replays saved the character Offline and shut down cleanly. They preserved the
original placements, geometry and links, with unrelated generators excluded
from the test index. The full-region gameplay replays also passed both
interactions and durable logout, then held on unrelated generator work.

The approved monster spell audit prepared all 1,140 eligible spell IDs.
Avalanche, Dark Vortex and Flame Chain use bounded projectile grids.
[Nether Streak 5370](world-object-data-audit.md#nether-streak-5370) applies
an empty enchantment that expires on the next heartbeat.
The pinned GDLE spellbook chance and cooldown
oracle passed. Monster wake, target-change, wound and critical-hit emotes use
the pinned ACE chance selector. Direct creature spell resistance feeds that
same selector after an accepted defense roll. Focused tests cover chance and
busy ordering, health bounds, accepted resistance, and stale cues after body
replacement. Attack taunts, kill taunts, death emotes and projectile-resist
dispatch remain open. The native corpse tests cover accepted item transfer and
nested inventory ownership.

## Retail window and panel layout

The installed retail client build 1802 under Wine moved the radar and chat
window in an isolated Academy session with an approved DAT set and SQLite.
Normal character logoff saved a new 168-byte gameplay-options block before
returning to the roster. Both panels restored at their new locations on
character reselection. A fresh game process and a fresh client process restored
the same two placements from the private database. This playback used the
debug server executable with SHA-256
`f409e570bf36e00175ffeda32295d59005dd92e5a5f4f1bd181d75f32cd82a97`.

The updated ingress parses optional timestamp and generic qualities sections
before preserving the exact opaque layout bytes. It accepts full options after
the authenticated LoginComplete receipt. The pinned ACE action and event, the
GDLE PlayerModule fixtures, and indexed retail `PlayerModule.cpp`,
`CPlayerModule.cpp` and `CPlayerSystem.cpp` establish the field positions and
the client's upload before logoff. The installed-client playback exercised the
radar and chat placements. The source-backed wire tests exercise the optional
sections and truncation separately.

The approved-DAT authenticated UDP regression `shortcut_and_layout_survive_routine_save_and_reentry`
passed in 58.73 seconds on the updated runtime test executable with SHA-256
`f899de47705aa3c4565cdcda9a4aedabc908c9a746155c08ef835ec9adb68a76`.
It verified that a premature upload was ignored, a fragmented layout was
saved during play, and a newer fragmented layout with generic timestamp data
was present in SQLite before the logoff roster returned. On the original UDP
session, the next PlayerDescription carried that layout byte for byte, along
with the saved shortcut, in the expected options order.

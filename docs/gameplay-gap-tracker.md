# BetterACE gameplay gap tracker

Baseline review started at BetterACE a233f9e. ACE 47edade3 supplies the wire reference. GDLEnhanced 353cbab5 supplies the combat and monster reference. Keep the existing safeguards and original item text.

The [action ledger](action-coverage.toml) indexes all 163 pinned enum members, including 149 registered GameAction handlers. Route coverage alone cannot establish gameplay parity.

A row is verified only for the stated checks. Record untested parts separately. The queue is ordered by player impact and available file ownership.

| Work | Status | Owner or next check |
|---|---|---|
| Player physics | Focused tests | [Physics checks](player-physics.md) cover 240 DAT jump releases, landing, falls, steep slopes, off-axis turns, shorelines and the Academy under ocean terrain. Retail with Decal crossed five Academy cells. [Slide casting](player-physics.md#slide-casting-and-position-updates) now accepts fresh grounded input after a gesture stop. [Idle reconciliation](player-physics.md#idle-stop-reconciliation) reduced three same-cell stop errors below 0.5 m. Retail with Decal completed seven casts and a standing jump without forced corrections. Short-tap travel, longer stalls, spells with authored displacement and two-client playback remain open. |
| Melee, Missile and Magic Defense | Formula and simulation tests passed | [Extreme skill and equipment bonuses](combat-probabilities.md#defense-at-the-skill-storage-boundary) still allow hits. Explicit immunities and item resistance have separate rules. |
| Ordinary chest view, loot and reset | Simulation tests passed | [Generation, exclusivity, quest timers and relock](chests-and-lockpicks.md). Checked 146 quest chest templates. Partial transfers and custom quest scripts remain unsupported. |
| Lockpick skill and consumption | Focused tests passed | Charge, proficiency and failed roll rollback |
| Player gifts | Verified in UDP | Partial stacks and loaded bags, with SQLite ownership in separate sessions |
| Negotiated trade | Verified in UDP | Retail bag drag offers the contents. Explicit bag offers reserve the whole pack. Checks cover preview, reset, acceptance, ownership and disconnect. See [scope](player-exchange-and-books.md). |
| Equipment upgrades | Catalog, transactions and UDP | [24 recipes](equipment-recipes.md) cover Ivory, Leather, Sandstone, tethers, slayer stones and augmentations. Equipped targets and tailoring remain open. |
| Cooking, Alchemy and generic result recipes | Focused tests passed | Catalog join, generated items on success and failure, Alchemy vital costs. Tests passed on the accepted pack. |
| NPC action, world, admin and fellowship messages | Focused tests passed | 30 m boundary, fellowship and login filters, admin subscription, five packet layouts. Live playback pending. |
| Vendor bags and single-service purchases | Focused tests passed | Backpack 136 and Strength Other with UDP and SQLite. Mixed service carts and casting animations remain unsupported. |
| Unique resale and equipped vendor sales | Queued | Need retained vendor ownership and equipment removal receipts |
| NPC fellowship locks and shared quest stamps | Focused tests passed | Two-member shared stamp, quest branches, named relocks, rejoin cutoff, delayed group refresh and packet ordering |
| Emote dispatch audit | Catalog scanned | [Execution findings](emote-behavior-audit.md) and [matrix of 38 categories and 103 observed action codes](emote-category-matrix.md). A full script replay remains open. |
| NPC questions and speech | Focused tests passed | HearChat, ReceiveTalkDirect, type 7 Yes/No, timeout, stale replies and session replacement. Full dialog replay remains open. |
| NPC skill awards and Vitae | Focused tests passed | Skill transition and XP receipts, level-up vital refill, penalty, recovery, spell removal and stale proposals |
| Linked activation, door and item emotes | Partial | [Instance checks, door observers and owner messages](interaction-emotes.md). [Compound responses](compound-emotes.md) include activation cooldown, script priority and private Talk. |
| Portal Use and Portal triggers | Verified in UDP | [Denial, ordering and saved destination](portal-emotes.md). Crash replay between traversal and callback remains open. |
| Idle and birth emotes | Simulation fixtures | Heartbeat interval, motion, combat exclusion, recovery and fresh creatures including scripts supplied in the spawn batch. [Generated world items](emote-behavior-audit.md) now include the Arena 2 portal broadcast. Ordinary static placements and failed roots stay silent. Live playback remains open. |
| NPC animation lifecycle | Focused tests passed | In-flight cancellation during region dormancy, separate Ready callback, player interaction ownership and actor retirement. January 1 and 15 preload tests cover shutdown during the delayed raid choice and the repeating event timer. A separate DeleteSelf test retains the archive until the final checkpoint. |
| Attack, Death and KillTaunt | Simulation fixtures | [Actor and target lifetime checks](emote-category-matrix.md#death-and-attack-cue-safety). Delayed branches still require available services. |
| Crowded generator spawns | Simulation tests | [ACE radial search](world-object-data-audit.md#crowded-spawns) for generated creatures and ground items. Verified published positions, invalid origins and wall rejection. |
| Generated creature retirement | Verified in UDP | [Delayed Death message and source release](emote-behavior-audit.md#generated-creature-retirement), ordinary corpse placement, a contended placement retry and looting followed by combat and logout. Static respawn and recovery of interrupted scripts remain open. |
| Vendor emotes | Focused tests passed | [Open, Buy, Sell, Close and vendor HeartBeat](emote-category-matrix.md#vendor-interactions). Busy vendors preserve current work. |
| Attuned and Bonded | Focused tests and UDP | [Transfer restrictions](#attuned-and-bonded-items), [NPC and stack checks](attunement.md) and [mixed death losses](bonded-death.md). Loaded bags work in player gifts and trades. |
| Ground item visibility | Verified in UDP | [Two-player transfer](ground-items.md) covers late arrivals, observer removal, a bag with 100 coins, transfer sounds and competing pickups with one winner. |
| Item Drop and PickUp | Focused tests passed | [Ground, chest and hook transfers](interaction-emotes.md), delayed Academy popups and Color Puzzle draw, message and saved flag. [Direct ground wield](interaction-emotes.md#picking-up-directly-into-an-equipment-slot) checks custody, placement and observer updates. Direct equip from external containers remains unsupported. |
| Equipment triggers | UDP and pack checks | [Quest changes](interaction-emotes.md), [Flying Carpet and Turkey Leg](equipment-force-motion.md) and [test sword continuations](item-speech.md). Turkey Leg checked against the pack. Retail animations unverified. |
| Direct inventory Use | Partial | [16 signal gems](signal-gems.md), [Crucible halves, 52 emote rewards, 295 contract gems, six attunement items and 121 item-creation templates](item-use-triggers.md). Silveran and tablet receipts verified over UDP. Downstream encounters need separate replays. |
| Facility Hub Portal Gem | Verified in UDP | [Gem 49563](facility-hub-gem.md) denies level 9 and sends level 10 to the hub. One saved completion, shared cooldown, retained item and repeat denial checked. BowCombat and missile mode return after transit. Both equipment slots and all 250 arrows persisted through re-entry. |
| NPC treasure | Verified in UDP | All 53 authored terms exercised in the loot generator. Three inventory grants verified against SQLite using an isolated fixture. |
| Passive pet casts on owners | Focused tests passed | [Twelve trade golems and Mouf](passive-pet-spells.md). Mouf's owner walks into range. Third-party gifts remain open. |
| NPC local speech, direct tells and yes/no prompts | Focused tests passed | Case matching, branch identity, expiry, replay and wire bytes |
| Creature animation links | Approved DATs | [34 affected templates](world-object-data-audit.md#creature-animation-links), including Primalist and Desert Cactus through loadout preparation. |
| Monster targeting | Simulation fixtures | Threat, tactics, combat pets, faction and Homesick. Cross-cell attacks and monster-only combat remain open. |
| Assess Person and Assess Creature | Focused tests passed | [Contest, cooldown, body lifetime and wake](creature-assessment.md). Added player vital colors, level and display options with simulation and message tests. Partial profile and self-assessment in UDP. NPC highlight masks compare unenchanted and enchanted maxima using the portal DAT formulas. Pack tests cover initial admission and loadout changes. Retail rendering is unverified. |
| Books and inscriptions | Verified in UDP | Owned blank book, edit permissions and SQLite saves. See [scope](player-exchange-and-books.md). |
| Housing | Authenticated UDP and simulation | [Guest lists, storage, boots and allegiance access](housing-permissions.md). [Hook placement and mounted use](housing-containers.md) include books, soundmakers, quest checks, doorbells, Mystical Mug casts and Snowmaker cooldowns. Linked dungeons and arbitrary mounted scripts remain open. |
| Player /die | Verified in UDP | [Countdown, interruption and recall policy](die-command.md). Full death tested in simulation. |
| Finish barber | Verified in UDP | [One MMD, one window, appearance validation, saved model and replay rejection](barber-services.md). Alternative body movement assets activate on re-entry. Developer opener checked separately. |
| Abandon contract | Verified in UDP | Login tracker, abandon reply, retained quest history and regrant after a later stamp |
| Channel index and list | Focused tests passed | Authorized requests, role checks, generation and packet layouts. Live playback pending. |
| Chess | ACE oracle, simulation and UDP | [Rules and play](chess.md) include two players, optional computer, visible pieces and saved scores. Piece animations and retail playback remain open. |
| Player commands | Catalog and UDP | [Names, prefixes and option aliases](player-commands.md). Legacy multiple-house selection is unsupported. |
| Age, birth and spell removal | Authenticated UDP | Queries ignore the target and return only the caller’s data. Spell removal waits for a committed save. |
| Timed and character-bound items | [Inventory rules](item-lifetimes.md) | Lifespan, remaining time, craftsman credit and separate use and wield restrictions. [Ground decay](ground-items.md#ground-decay) includes dropped bags and their contents. Housing storage timers remain open. |
| Salvaging | Pack and inventory checks | [Ust and material bags](salvage.md). Equipped items and stacks remain ineligible. |
| Sentinel buffs | UDP, SQLite and simulation | Self buffs and equipped clothing persisted separately after logout. [Remote and fellowship buffs](staff-command-matrix.md) check each wearer’s gear, shield and clothing eligibility, repeat use and stale member rejection. An optional trailing number selects the level for `@buff`. |
| Compatible staff commands | Partial | [Command matrix](staff-command-matrix.md). Verified `@save`, `@home` and `@teletype` across the Academy and Holtburg with UDP and SQLite. `@dist` reports distances for live combatants and static objects. Identifying a carried item replaces the selection and produces no distance output, as in ACE. Verified self, Academy static and starter wand over UDP. `@fellow-dist` checks current members in simulation. Sentinel `@mrt` is [session-only](housing-permissions.md#sentinel-barrier-toggle). UDP covers the public property and private reply. Simulation covers threshold crossings and staff views. SQLite covers rank, generation and transfers. |
| Four targeted items and spell 5370 | Pack and simulation tests | [Jester’s Baton, two Heartwood Wands and Rift Orb](world-object-data-audit.md#targeted-casters) have target handling. [Nether Streak 5370](world-object-data-audit.md#nether-streak-5370) uses ACE’s zero-duration enchantment. All 1,140 eligible monster spells prepare. |
| Missing region templates | Pack and DAT checks | [Eleven landblocks](world-object-data-audit.md#regional-factory-checks) checked individually. All eleven pass pack, catalog, geometry and creature preparation. [Three Monouga event placements](world-object-data-audit.md#geometry-follow-up) checked at their original coordinates. Live activation and retail entry unverified. |

Excluded from the implementation queue are incompatible backends, upstream stubs and console-only commands. No change to ACE, GDLE or authored content is planned.

## Adjacent checks

The approved pack tests also exercised recipe-table joins, success and failure
results, keyring charges, kit and consumable examine fields, shield buff
application and expiry, authored weapon descriptions, armor cleaving templates
and vendor service resolution. These checks use server data and projections.
Live retail display and animation still need separate verification.

## Attuned and Bonded items

The [pinned ACE world objects](https://github.com/ACEmulator/ACE/tree/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects)
use two independent properties. A read-only scan of 43,913 accepted templates
found 68 with Attuned 1 and Bonded 0, 2,309 with Attuned 0 and Bonded 1,
and 17 with Sticky Attuned 2. These counts include templates outside player
inventory. The original coin 27435 has both properties set to 1.

- **Voluntary transfers.** ACE `WorldObject.cs` 1064–1066 and
  `Container.cs` 983–985 check attunement recursively. BetterACE checks
  property 114 for outbound moves, drops, stack operations and player
  exchanges. The inventory tests in `tests/actions.rs` cover an attuned
  world pickup, denial of owned house storage and split-to-wield.
  `tests/exchange.rs` covers direct, equipped and nested refusals.
  A gift or explicit bag offer changes ownership of the entire tree.
  The retail trade window sends individual item IDs for a loaded bag.
  Worn items use the same binding checks. Unrelated items in the same
  inventory remain transferable.
- **Refusal feedback.** ACE `Player_Inventory.cs` 870, 1391, 2524 and
  3262 use AttunedItem (0x426) for external moves, drops, splits to
  the ground and gifts. The other stack paths use zero at lines 2328,
  2666 and 2980. See `attuned_replies_match_ace_player_inventory`.
  The two-player UDP test `attuned_coin_and_its_bag_refuse_drop_gift_and_trade_privately`
  checks the private errors and trade message order for coin 27435 and
  its bag, unchanged saved revisions and bytes, and no partner preview.
  See [player exchange](player-exchange-and-books.md).
- **NPC gifts.** ACE `Player_Inventory.cs` 3417–3425 excludes only
  Sticky items and containers holding them from automatic acceptance.
  [Scripted gifts and stack identity](attunement.md) covers Give, Refuse,
  unmatched items and the saved property checks for the whole bag.
  The Alcott UDP fixture checks removal of a bag and its coins in one
  SQLite transaction, private burden and coin totals, and cleanup of the
  giver's item sequences. The server preserves both properties across
  splits and rejects merges with different binding properties.
  [Sticky house deeds](deed-handin.md) use the housing transaction for
  an eligible NPC. A Town Crier replay checked rejection of an invalid
  amount and atomic receipt of a current deed and ownership release.
- **Death.** ACE `Player_Death.cs` 481–505, 560–566 and 1022–1039
  selects by property 33. A direct check of `select_death_items` with a
  four-unit stack, level 100 and one allowed loss yielded one unit for
  Normal (0), no loss for Bonded (1) and Sticky (2), four units dropped
  for Slippery (-1) and destruction for Destroy (-2). Suppression
  prevented all five losses. See `bace-interactions/tests/death_items.rs`
  for the compiled ACE ordering vectors and suppression checks.
  [Bonded items on death](bonded-death.md) covers simultaneous losses,
  equipped items, destroyed subtrees, persistence and observer output.
  Set tiers recalculate in dequip order before vital restoration. Tests
  cover set 5 losing its fourth piece, reassignment of the shared spell,
  sequential losses, item levels and private owner updates. Live retail
  rendering of the tier change remains unverified.
  The simulation tests include the transfer of Attuned-only property
  to a player corpse and rejection of an altered split.
  In an authenticated UDP replay the player looted ten Attuned-only
  Raider Lightning Arrows from a golem corpse. Dropping them and splitting
  nine to the ground each returned 0x426. All ten remained with the player
  on logout.

## Inventory and equipment follow-up

| Area | Evidence and scope |
| --- | --- |
| [Player exchange](player-exchange-and-books.md) | Authenticated UDP checks cover a wand equipped after a bag gift, re-entry while the donor stays online, stale offers, declines, and both acceptance messages. Busy, capacity, combat and Olthoi feedback still need individual client replays. |
| Coin totals and item targeting | Login and vendor tests cover carried currency and burden. Item-cast tests cover the resistance threshold and separate wield permission. The combined trade, purchase and relog sequence needs a client replay. |
| [NPC gifts](attunement.md) | A second session cannot replace the first hand-in. The Holtburg UDP test covers rejection before save, successful retry with the same bag, sound, confirmation text and both saved removals. Emote continuation across restart is unsupported. |
| [Sets and death](bonded-death.md) | Coverage includes ordinary unequip, stale set casters in a pack and multiple equipped NoCorpse drops. |
| Mana depletion | The compiled ACE spell routing fixture checks all 24 active item, creature and life magic routes, including the six legacy aura categories. |

At ACE `47edade3`, `Player_Tick.cs` lines 681–699 call
`Creature_Magic.RemoveItemSpell` after depletion. Lines 154–164 of
`Creature_Magic.cs` use `Spell.HasItemCategory` (lines 337–353 of
`Entity/Spell.cs`). The DAT uses ItemEnchantment 3 and CreatureEnchantment
4 as in `ACE.Entity/Enum/MagicSchool.cs`. The runtime uses these DAT values
for both equipment activation and depletion. The frozen save enum stays
unchanged. Run `cargo test -p bace-runtime --test generator_enchantments`.

### Give and trade follow-up

- [Player transfers](player-exchange-and-books.md) cover walking into range,
  manual interruption, Olthoi refusal, direct gifts of equipped gear and
  equipped trade offers. [NPC Give](attunement.md) also approaches the
  recipient. Pet and deed routes check Olthoi recipient eligibility.
- [Worn NPC hand-ins](attunement.md) cover a forced save rejection and
  successful retry with an equipped wand. Simulation covers partial stacks.
- [Automatic deed returns](deed-handin.md) walk into range. An authenticated
  UDP replay verified cancellation and retry against SQLite. Turning toward
  an already reachable NPC and exact retail animation timing remain unverified.
- A two-player UDP replay covers player bag transfers. A retail-client
  replay of multiple equipped world drops and the next queued death is
  still outstanding.

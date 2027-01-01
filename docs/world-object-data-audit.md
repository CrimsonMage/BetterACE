# BetterACE world object data audit

The approved world pack preserves all 43,913 template identities and every checked numeric and spellbook value. A correction to optional death trophies removes a common regional admission failure. Eleven blocks still fail the content preparation checks below. Full gameplay coverage remains unverified.

## Evidence and scope

The source is ACE-World-16PY-Patches v0.9.295 from [the baseline pins](baselines.toml). The object model and behavior references in official ACE at `47edade3bd3f6044b676d4eb877c4965c7eda62b` are `Source/ACE.Database/Models/World/Weenie.cs`, `Source/ACE.Entity/Models/Weenie.cs`, `Source/ACE.Entity/Enum/WeenieType.cs`, `Source/ACE.Server/Factories/WorldObjectFactory.cs` and `Source/ACE.Server/WorldObjects/Monster_Magic.cs`.

| Artifact | SHA-256 or identifier |
| --- | --- |
| Release archive | `fd35cff8b2cea8408ae13839b9b1862c30452a1013f43eb62ec83c25349bd148` |
| Uncompressed SQL | `98caa038a27d2620bc4b644e62150aa4eec7754251c6313aaa959c3b11f784a8` |
| Accepted manifest filename | `9e13cd054bc6c25935d5c912d38fd91c02e762ed0cc36e088f9bf3c0fd20b784.manifest` |
| Pack | `508e54fa6e006f9ba99b39bc6c8aec062da4d98b91d271e4ab92d8f01a45bac9` |

These are results of one-off, read-only local probes. The committed import regression is `bace-import/tests/complete_world.rs::unchanged_pinned_complete_release_extracts_every_table_and_builds_one_pack`. The audit used the existing accepted generation and import report without rerunning MariaDB extraction. No private assets are included.

## Source to pack

1. Scan the manifest generation in key order. Decode namespace 1 with `bace_content_tools::decode`, check WCID against the key and recompile. All 43,913 records recompiled byte identically. Independently parse the SQL inserts and match each WCID, class name and type. No missing, extra or different identities were found.
2. Decode all 915,050 world records in namespaces 16 through 45 and check record identity. The remaining entries in the 1,011,980 record pack are 38,152 regional indexes, 14,862 link indexes and three aggregates. The 54 reconstructed table counts match the import report, totaling 2,827,409 source rows including 1,868,446 template property rows.
3. Independently compare SQL properties keyed by WCID and property or spell ID. Normalize MySQL booleans and compare floating point values at the stored width (f64 properties and f32 spell weights). All 1,266,346 keys and values matched with zero extras.

| Property | Rows compared |
| --- | ---: |
| Integer | 505,423 |
| Float | 311,562 |
| Data ID | 224,081 |
| Boolean | 179,632 |
| Spellbook | 45,045 |
| Instance ID | 249 |
| Integer64 | 354 |

The other 602,100 property rows were counted and structurally decoded. Field comparisons remain open for strings, book pages, attributes, skills, body parts, emotes, generators, create lists and other structured fields. The scan also leaves individual index relations and world row values to be compared against SQL.

## Regional admission

`bace_content::inspect_world_references` reported 171 unresolved references in 1,254,236 checks. They comprise 116 generator, 19 create list, 9 emote, 19 child GUID, 5 wielded treasure and 3 static placement references. A generator can reference a treasure table, so this count alone cannot establish region impact.

A second pass reproduced the dependency walk in `bace-runtime/src/world_content.rs`. Group all 365,195 static placements and 165,465 encounters by landblock. For each block, follow create lists and generators recursively, excluding generators with `where_create & 0x40 != 0` and skipping child IDs 0 and 3666. Deduplicate WCIDs per block. The graph reached 29,366 distinct IDs from 19,362 distinct roots, with at most 1,570 IDs per block.

**24 missing template IDs were reachable in 12,214 of 38,152 blocks.** Four are optional death trophies. The remaining 20 affected 11 blocks before the factory checks below. Block 1A73 occurs in both groups.

| Absent WCIDs | Blocks in the dependency walk (hex) |
| --- | --- |
| 34081, 34198, 39107, 39109 | 12,204 blocks each, including 0972 and 0978 |
| 36576 | 00A3, 00D5, 00DB, 00E9 |
| 39896 and 44514 | 00B7 |
| 39897 and 44515 | 00B8 |
| 39895 and 44554 | 00B9 |
| 45498, 45499, 45500 | C6A9 |
| 47238, 47257, 47276, 47314, 47333, 47352, 47371, 47409 | 1A73 |
| 71372, 71375 | 8765, 8966 |

### Harvest Reaper death trophies

For example, encounter generator 1960 in block 0972 reaches 87049, which can spawn Harvest Reaper 36443. Its create-list rows 58333, 58337, 58339 and 58345 request the absent trophies 39107, 39109, 34198 and 34081. All four rows have destination 9 (`ContainTreasure`) with weight 0.4.

At the official ACE pin, `WorldObjects/Creature_Death.cs::GenerateTreasure` calls `WorldObjects/Creature_Equipment.cs::CreateListSelect` before creating the selected objects. `Factories/WorldObjectFactory.cs::CreateNewWorldObject` returns null on a missing WCID. The caller awards nothing for that selection. Deleting the row before selection would change the chances of other drops.

BetterACE's `world_content::prepared_death_source` resolves missing probabilistic creature trophies to the selector's empty WCID 0. This applies only to type 10, destination 9 and weights strictly between 0 and 1. The world content walk, generator catalog and prepared death policy use the same rule. The authored template and hash are retained. Explicit tombstones and lookup errors still fail. This change introduces no simulation I/O or geometry exceptions.

The committed `bace-runtime/src/world_content.rs` tests exercise the default-rate selection order, draw count, empty result, strict required references, original Harvest Reaper rows, block 0972 and its complete generator catalog. The original ACE selection vectors are in `bace-loot/tests/fixtures/create-list.csv`. Both runtime tests passed against the local build, including the opt-in accepted pack test.

The read-only probes invoked the actual `world_content::prepare` on the same accepted generation before and after the change. A systematic sample of every 61st affected block in ascending order (200 blocks) and a separate early-block sample (247 blocks) covered 443 distinct blocks. All 443 previously failed on 39107 and now pass this step. The full generator catalog also prepared for 0972, 0978, 0979, 097A and 097B using default treasure assets. These checks stop before DAT geometry, simulation admission and client entry.

### Regional factory checks

The accepted pack test `missing_factory_rows_in_the_eleven_flagged_landblocks`
checks all 11 blocks individually. The region and generator catalog now follow
ACE `47edade3` for missing direct Shop entries on vendors and plain Wield entries
on creatures. The original templates and row order remain intact. Tombstones,
decode errors and required references to the same WCID still block preparation.

| Blocks | Result |
| --- | --- |
| 00A3, 00D5, 00DB, 00E9 | Region and generator catalog prepare. Lord Haranue Amarand (36085) lacks equipment 36576. |
| 1A73 | Region and generator catalog prepare with eight absent Wield entries on Ascendant Drudge (35780). |
| C6A9 | The region catalog prepares. Vendor 45501 skips the three absent Shop rows and keeps the other listings in order. |
| 00B7, 00B8, 00B9 | Linked generator 1154 retains the slots for children 39896, 39897 and 39895, respectively. |
| 8765, 8966 | Day and night profiles retain slots for absent children 71372 and 71375. |

ACE `WorldObjects/Vendor.cs` lines 133–155 skip a failed top-level factory
lookup. `WorldObjects/Creature_Equipment.cs` lines 613–629 and 648–655
select the equipment list before skipping a missing object. Plain Wield
ignores Shade for probability. A separate equipment regression checks that
an absent item leaves the following treasure group's draw intact.
WieldTreasure, nested vendor contents and other required dependencies keep
their existing checks.

### Missing generator children

At ACE `47edade3`, `WorldObject_Links.cs` lines 20–29 and
`WorldObject_Generators.cs` lines 589–625 turn generator links into ordered
profiles. `Entity/GeneratorProfile.cs` lines 190–229 and 236–257 attempt the
factory lookup at spawn time. A missing direct WCID consumes that queued
attempt without adding a member. Other profiles retain their probability,
capacity and order.

BetterACE records absent direct WCIDs during cold preparation. A linked
child requires an explicit cell, no child links of its own and a direct
generator parent with a non-treasure profile. Missing ordinary roots,
non-generator links, removed templates and decode errors still block
preparation. Missing targets never get a physical shape or an accepted pose.

The accepted pack regression checks all eleven regions and preserves the
original link IDs and order. The DAT test
`missing_generator_children_keep_slots_through_geometry_preparation`
checks generator definitions for the five regions above with absent spawn
targets. The one-ID worker test
`missing_factory_consumes_one_slot_and_leaves_the_seed_for_its_sibling`
checks that the empty attempt publishes no item and its valid sibling
receives the unused ID. The bounded pool accepts that ID only after the
simulation acknowledges the matching empty result. Placement failures
and pending receipts do not qualify. Live retail entry remains unverified.

### Geometry follow-up

A separate run of `VerifiedRegionAssets::prepare` using the approved
`region_geometry.rs` fixture settings succeeded on all eleven blocks.
C6A9 setup 0x02000325 has a 19.21 m step height. ACE `47edade3`
`Physics/PhysicsObj.cs` lines 412–444 uses the stationary object's
collision primitives. Its step height only matters to a moving body.
BetterACE now validates stationary primitives separately and retains the
moving body limits. `tests/c6a9_geometry.rs` checks placement, clearance
and swept collisions against both original 48 m cylinders across cells
C6A90027 and C6A9002F. No static placements changed.

The three imprisoned Monougas in 1A73 use collision setup 0x020016FE
at scale 10. ACE `Physics/PartArray.cs` lines 236–247 scales the original
step height. `Physics/Transition.cs` lines 458–490 and 847–885 divide a
descent longer than the primary sphere diameter into two half-steps on
multi-sphere bodies. The 13.825 m descent becomes two 6.9125 m probes.
Both reuse the same cell, dynamic colliders and sweep budget. Any contact
on the first sweep stops the second. The bounds for single probes,
players and airborne movement remain unchanged.

| Event generator | Creature | Original cell |
| --- | --- | --- |
| 87344 | Giant Imprisoned Monouga 35748 | 1A730124 |
| 87347 | Large Imprisoned Monouga 87348 | 1A73019D |
| 87351 | Huge Imprisoned Monouga 87352 | 1A7301B7 |

`region_geometry/generators.rs` checks the original generator rows and
validates each placement against the DAT with no other actors present.
`geometry_movement.rs` covers first and second half contacts, an intervening
actor, a gap beyond reach and airborne and player restrictions. Live event
activation and retail playback remain unverified.

### Creature animation links

`tests/creature_motion_links.rs` verifies 34 templates from the eleven
regions against the approved DATs. For the reviewed maneuver tables,
ACE `47edade3` `Monster_Melee.cs` lines 267–308 and `MotionCommand.cs`
lines 438–532 prefer the original attack motion, then look for a simpler
motion at the same height with a Ready link in that stance. BetterACE
requires real motion and attack hooks. The tests preserve the original
attack type and order and check the absent optional weapon rows.

Primalist 49516 has only HandCombat Ready. The passive NPC path in
`Creature.cs` line 146 does not require a NonCombat death motion.
Desert Cactus 52290 is an attackable stationary target. Its AiImmobile
and NeverAttack flags prevent movement and attacks under
`Monster_Navigation.cs` line 89 and `Monster_Combat.cs` lines 154–157.
The tests cover both through loadout preparation and retain the cactus
death animation. Live combat and client animation playback remain open.

### Crowded spawns

ACE `47edade3` in `Physics/PhysicsObj.cs` lines 2408–2435 enables sliding.
`Physics/Common/ObjCell.cs` lines 150–158 distinguishes environmental
blocking from object overlap. `Physics/Transition.cs` lines 336–447 and
`Physics/Animation/AFrame.cs` lines 154–191 define the radial samples.
A generated item or creature tries its original point first. Only an
actor overlap after static validation can start a search. The first
candidate on each circle is north. Subsequent samples run clockwise.
The search reaches 4 m, or 2 m for radii below 0.125 m.

BetterACE retains its own placement checks. The search stays in the
admitted cell, sweeps each sphere against static geometry and validates
the candidate against current actors. There are at most 320 alternate
probes per root, shared across scatter attempts. The tests in
`kernel/generator_mixed/placement_tests.rs` check three mixed spawns,
the actual positions in birth events, an invalid starting point and
a walled enclosure with free space outside.

## Monsters and NPCs

The runtime's `generator_preparation::is_creature_template` accepts 9,327 templates comprising 7,831 creatures, 1,179 vendors, 17 cows, 12 game pieces, 29 pets and 259 combat pets. Of these, 4,625 meet the passive NPC property predicate. The remaining 4,702 include controllers and templates that may never spawn. The runtime separately handles zero-vital controllers. Among all 9,327 templates, 6,964 have emotes, 2,646 have spellbooks and 5,726 have create lists.

* The portal DAT probe decoded collision setups for all 43,913 templates (3,909 unique setups) and every nonzero actor combat maneuver table (7,210 actors, 63 tables). The actor motion check failed for 43 creature templates. Four WCIDs 4262 through 4265 point to missing DAT record `0x09000085`. Another 39 lack a usable motion ID. Of the 43, 38 occur in the regional graph, including 27 direct roots. `region_activation.rs` requires motion data when preparing creatures. These checks leave individual animation chains, physical placement and geometry unverified.
* Across the pack, 45,045 spellbook rows (2,356 distinct spells) and 3,907 nonzero SpellDID properties (2,736 spells) resolve in both DAT and server data. In the approved run of `bace-runtime/tests/monster_magic.rs::generated_monster_spellbooks_and_cast_motions`, all 1,140 distinct type 10 spells with a book weight of at least 2 prepared. The two [Nether Streak](#nether-streak-5370) IDs have distinct impact paths. Lower weights are outside this preparation count. The test exercises selection and cast motions on four generated creatures.
* Of 7,723 templates with emotes, 7,720 pass `bace_emotes::NativeProgram::prepare` with default limits. Three have out-of-range probabilities. WCID 31290 has 100 in set 51651 (block 2581). WCIDs 48821 and 48822 have 8 and 16 in sets 62613 and 62614 (block 5863). The scan found 71,756 emote sets and 154,306 actions across 103 action codes. One of 7,392 positive action spell references fails the combined DAT and server check, spell 8185 on WCID 34952, action 174239, type 19 (block 0062). Successful program preparation leaves runtime triggers, target selection and individual action effects unproven.

### Nether Streak 5370

Two creature templates have this spell in the accepted pack, Shadow's Breath
(44480, weight 2.03) and Vicious Margul Roamer (88139, weight 2.05).
The Portal DAT specifies a Void enchantment projectile with creature target
mask 16 and no enchantment payload. The world row provides a base intensity
of 120 and variance of 34 but omits the damage duration and all three stat
modifier fields.

At ACE `47edade3`, [SpellId.cs](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Entity/Enum/SpellId.cs#L5354-L5379)
calls 5370 `TestStreakDoTMajor`. The level VIII spell `NetherStreak8` is
5348. They share the same display name and projectile WCID 43231. The
level VIII spell uses category 639 and direct damage of 126–162. The
test spell uses category 246 and meta type 15.

[SpellProjectile.OnCollideObject](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/SpellProjectile.cs#L309-L324)
calls CreateEnchantment on a successful type 15 hit. `SpellBase.cs` lines
75–85 leave the DAT duration at zero for this type. `SpellProperties.cs`
lines 111–161 and 242–252 supply zero duration and stat fields when
`DotDuration` and the modifiers are absent. `EnchantmentManager.cs`
lines 210–268 and 1220–1267 create the entry and check its stat key on
the heartbeat. Key zero supplies no damage. The first heartbeat removes
the entry under `PropertiesEnchantmentRegistryExtensions.cs` lines 239–259.

The native loader limits these defaults to the reviewed empty 5370 record.
`generated_monster_spellbooks_and_cast_motions` checks both monsters,
their spell selection, the two DAT and world definitions and the complete
eligible spell set. `ace_test_streak_defaults_only_for_the_reviewed_empty_projectile`
rejects incomplete lookalikes. The simulation regression
`ace_test_streak_lands_without_vital_damage_and_expires_on_the_next_heartbeat`
checks contact, caster attribution, unchanged health and expiry.

## Items

An explicit weapon subset comprises 746 missile launchers, 201 ammunition templates, 2,948 melee weapons and 423 casters. Of these 4,318 templates, 2,710 have spellbooks. Generic objects have several uses, so this subset avoids estimating total player inventory from type alone.

* `bace-runtime/tests/item_activation.rs` checks 133 targeted caster sources. All 133 meet the [creature activation checks](#targeted-casters) in the accepted pack. All 86 distinct shared spell effects prepare in isolation. Effect preparation alone does not validate payment or activation.
* `game_runtime/healing_kits/scroll.rs::accepted_scrolls_resolve_their_own_ace_school_and_power` checks 2,513 scrolls covering 2,413 spells. The entered-session scroll regression covers a known spell and learning Strength Other I from WCID 1557 with persistence on reentry.

The remaining evidence needed includes field-level comparisons of structured properties, live preparation of affected regions, execution of emote actions and per-type checks of spawned equipment, item mutations, appraisal and persistence. No upstream data was changed by this audit.

### Targeted casters

The caster's TargetType and the DAT spell's NonComponentTargetType are
independent. At ACE `47edade3`, [Player_Use.cs lines 39–90](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player_Use.cs#L39-L90)
resolve the owned source and target and check use requirements before
requesting a targeted spell. [Player_Magic.cs lines 427–478](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player_Magic.cs#L427-L478)
apply the spell mask to Item Enchantment. The four sources below all request
a creature (Int94 = 16). Their spell masks differ from the other 129.

| Source WCID | Spell | DAT mask | Result |
| --- | --- | ---: | --- |
| Jester's Baton 37540 | Arcane Death 4264 | 0 | One War bolt aimed at the selected creature |
| Corrupted Heartwood Wand 53332, 53334 | Ring of Skulls II 6320 | 0 | Nine Void projectiles around the caster after checking the selected creature |
| Rift Orb 36229 | Brittlemail VII 2100 | 6 | Armor reduction on the other creature's current enchantable shield |

ACE `Player_Magic.VerifyNonComponentTargetType` accepts creature targets
for Vestements. `Entity/Spell.IsNegativeRedirectable` and
[WorldObject_Magic.cs lines 2077–2143](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/WorldObject_Magic.cs#L2077-L2143)
supply the negative armor redirect. Self targeting fails before payment.
The wearer remains the target for range, permissions, incarnation and
resistance. A missing shield or ResistMagic of 9999 or higher leaves the
wearer unaffected. The server checks live equipment after item payment.

The simulation tests in `kernel/item_activation/tests.rs` use synthetic
gestures and costs. They check item receipts, projectile count and direction,
and the shield registry including a stale owner, a reserved shield and a
shield removed during payment. A qualifying shield with base armor 300
has derived ShieldValue 80 after the committed cast. The native profile
test checks ResistMagic 9998 and 9999 on equipped shields, including a
fresh item with no login metadata. The accepted-pack test independently
checks spell and source properties. Exact no-shield chat is unsupported.
Retail animation and full pack-backed client casts remain unverified.

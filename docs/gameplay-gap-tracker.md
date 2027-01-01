# BetterACE gameplay gap tracker

Baseline review started at BetterACE a233f9e. ACE 47edade3 supplies the wire reference. GDLEnhanced 353cbab5 supplies the combat and monster reference. Keep the existing safeguards and original item text.

A row is verified only for the stated checks. Record untested parts separately. The queue is ordered by player impact and available file ownership.

| Work | Status | Owner or next check |
|---|---|---|
| Ordinary chest view, loot and reset | Simulation tests passed | [Generation, exclusivity and relock](chests-and-lockpicks.md). Quest gates and partial transfers remain unsupported. |
| Lockpick skill and consumption | Focused tests passed | Charge, proficiency and failed roll rollback |
| Player gifts | Verified in UDP | Partial stack and SQLite ownership in separate sessions |
| Negotiated trade | Verified in UDP | Offer reservation, acceptance, ownership and disconnect. See [scope](player-exchange-and-books.md). |
| Cooking, Alchemy and generic result recipes | Focused tests passed | Catalog join, generated items on success and failure, Alchemy vital costs. Tests passed on the accepted pack. |
| NPC action, world, admin and fellowship messages | Focused tests passed | 30 m boundary, fellowship and login filters, admin subscription, five packet layouts. Live playback pending. |
| Vendor bags and single-service purchases | Focused tests passed | Backpack 136 and Strength Other with UDP and SQLite. Mixed service carts and casting animations remain unsupported. |
| Unique resale and equipped vendor sales | Queued | Need retained vendor ownership and equipment removal receipts |
| NPC fellowship locks and shared quest stamps | Focused tests passed | Two-member shared stamp, quest branches, named relocks, rejoin cutoff, delayed group refresh and packet ordering |
| Emote dispatch audit | Active | [Catalog and execution findings](emote-behavior-audit.md) |
| NPC local speech, direct tells and yes/no prompts | Focused tests passed | Case matching, branch identity, expiry, replay and wire bytes |
| Monster targeting | Simulation fixtures | Threat, tactics, combat pets, faction and Homesick. Cross-cell attacks and monster-only combat remain open. |
| Assess Person and Assess Creature | Focused tests passed | [Contest, cooldown, body lifetime and wake](creature-assessment.md). Partial profile and self-assessment in UDP. |
| Books and inscriptions | Verified in UDP | Owned blank book, edit permissions and SQLite saves. See [scope](player-exchange-and-books.md). |
| House finder, guest boots and hidden hook use | Focused tests passed | [Housing coverage](house-finder-and-activation.md) includes UDP and SQLite for listing and storage. Live guest transit and mounted use unverified. |
| Player /die | Verified in UDP | [Countdown, interruption and recall policy](die-command.md). Full death tested in simulation. |
| Finish barber | Queued | Validate selected appearance and persist |
| Abandon contract | Verified in UDP | Login tracker, abandon reply, retained quest history and regrant after a later stamp |
| Channel index and list | Focused tests passed | Authorized requests, role checks, generation and packet layouts. Live playback pending. |
| Chess | Queued | GamePiece admission and match actions |
| Compatible staff commands | Queued | See staff-command-matrix.md, starting with missing in-world routes |
| Spell 5370 and four targeted items | Investigate | Preserve source records, check intended effect and target types |
| Missing required region templates | Investigate | See world-object-data-audit.md, verify 11 landblocks individually |

Excluded from the implementation queue are incompatible backends, upstream stubs and console-only commands. No change to ACE, GDLE or authored content is planned.

# BetterACE gameplay gap tracker

Baseline review started at BetterACE a233f9e. ACE 47edade3 supplies the wire reference. GDLEnhanced 353cbab5 supplies the combat and monster reference. Keep the existing safeguards and original item text.

A row is verified only for the stated checks. Record untested parts separately. The queue is ordered by player impact and available file ownership.

| Work | Status | Owner or next check |
|---|---|---|
| Ordinary chest view, loot and reset | Simulation tests passed | Live view and reset pending |
| Lockpick skill and consumption | Focused tests passed | Charge, proficiency and failed roll rollback |
| Player gifts | Active | Exchange agent |
| Negotiated trade | Active | Exchange agent |
| Cooking, Alchemy and generic result recipes | Focused tests passed | Catalog join, generated items on success and failure, Alchemy vital costs. Stage validation underway. |
| NPC action, world, admin and fellowship messages | Focused tests passed | 30 m boundary, fellowship and login filters, admin subscription, five packet layouts. Live playback pending. |
| Vendor containers, service spells, unique resale and equipped sales | Active | Exercise both stock paths |
| NPC fellowship locks and shared quest stamps | Focused tests passed | Two-member shared stamp, quest branches, named relocks, rejoin cutoff, delayed group refresh and packet ordering |
| Emote dispatch audit | Active | Trace actions and triggers through host mutation, save, output and failure branches |
| Monster targeting | Queued | Threat, tactics, pets, faction and cell visibility |
| Assess Person and Assess Creature | Queued | Contest, cooldown, wake and public profile |
| Books and inscriptions | Active | Page access, permissions and saves |
| House finder, guest boots and hidden hook use | Active | Verify redirects and access changes |
| Player /die | Queued | Countdown, cancellation and recall policy |
| Finish barber | Queued | Validate selected appearance and persist |
| Abandon contract | Queued | Player action and refreshed contract list |
| Channel index and list | Focused tests passed | Authorized requests, role checks, generation and packet layouts. Live playback pending. |
| Chess | Queued | GamePiece admission and match actions |
| Compatible staff commands | Queued | See staff-command-matrix.md, starting with missing in-world routes |
| Spell 5370 and four targeted items | Investigate | Preserve source records, check intended effect and target types |
| Missing required region templates | Investigate | See world-object-data-audit.md, verify 11 landblocks individually |

Excluded from the implementation queue are incompatible backends, upstream stubs and console-only commands. No change to ACE, GDLE or authored content is planned.

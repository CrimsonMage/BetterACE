# Player recall commands in BetterACE

The retail client resolves aliases locally and sends one empty game action per command family. The command table accepts upper and lower case, so `/LS` and `/ls` send the same request. The table uses the slash spelling. The client also accepts `@` as a command prefix.

| Destination | Client commands | Game action |
|---|---|---|
| Bound lifestone | `/lifestone`, `/lif`, `/ls` | `0x0063` |
| Personal or account house | `/house recall`, `/house re`, `/hor`, `/hr` | `0x0262` |
| Allegiance villa or mansion | `/house mansion_recall`, `/house alleg_recall`, `/house ma`, `/hom`, `/hoa` | `0x0278` |
| Allegiance hometown | `/allegiance hometown`, `/allegiance ho`, `/alh`, `/ah` | `0x02AB` |
| Marketplace | `/marketplace`, `/mar`, `/mp` | `0x028D` |
| PK arena | `/pkarena`, `/pka` | `0x0027` |
| PK Lite arena | `/pklarena`, `/pla` | `0x0026` |

The house and allegiance subcommands also accept the command names `/hou` and `/all` respectively. Retail source evidence comes from CrimsonMage/retail_client_source at `da50a013`, INDEX pack 07. See `ClientCommunicationSystem.cpp` lines 11519–11529, 13987–14029 and 14900–17555, and the event calls in `CM_Character.cpp`, `CM_House.cpp` and `CM_Allegiance.cpp`. This evidence covers client source inspection. It does not establish a live retail client run.

## Server behavior

Pinned ACE `47edade3` supplies the game action handlers and `Player_Location.cs` policy. The independent action and output vectors live in `bace-wire/tests/fixtures/recall.tsv` and `bace-runtime/tests/fixtures/recall_output.tsv`. The runtime admission test `all_retail_recall_actions_reach_the_authenticated_dispatcher` sends literal action IDs through the bound dispatcher. The server uses the authenticated reliable sequence for authority. Academy restrictions, PK restrictions, destination availability and motion checks still apply.

Marketplace uses the accepted portal template WCID 23032. The pinned ACE-World destination and ACE default agree on cell `0x016C01BC`, coordinates `(49.206, -31.935, 0.005)` and quaternion `(w=0.707107, x=0, y=0, z=-0.707107)`. The command takes 14 seconds. The server adds the normal vertical clearance of 0.005 metres times the player scale to the authored height before collision checks and persistence. The approved-asset test `marketplace_recall_lands_in_the_authored_cell_and_saves_over_udp` checks the saved position, orientation, teleport output and grounded materialization.

Both house recalls use the linked Slumlord's exact position. ACE `Player_Location.cs` calls `Teleport(house.SlumLord.Location)` and the equivalent for allegiance housing. All 46 Slumlord templates in the approved world pack have both Ethereal and IgnoreCollisions. The authenticated house replay checks the cell and horizontal position within one millimetre. Player ground clearance and normal teleport validation still apply. A genuine obstruction rejects the recall.

BetterACE resolves ownership from durable house records during bounded preparation. The simulation checks the account or monarch when starting and finishing the animation. For allegiance recall the monarch character must own a villa or mansion with current allegiance guest access. The SQLite transaction that saves the teleport checks the access generation, ownership and, when applicable, the current membership and guest grant. Revocation between animation and save therefore prevents a stale teleport. A recall never authorizes a storage transfer. These checks are covered by `bace-simulation/tests/recall_destinations/recall_motion.rs`, `bace-db-sqlite/tests/sqlite/placements/recalls.rs` and the approved-asset test `house_recall_lands_at_the_purchased_slumlord_over_udp`.

The four academy exit portals in the accepted ACE-World pack (WCIDs 29337–29340) author an immediate `SetBoolStat` action clearing `RecallsDisabled` (107). See ACE `Portal.cs` calling `EmoteManager.OnPortal`, `EmoteCategory.Portal` (4) and `EmoteType.SetBoolStat` (69). BetterACE recognizes this unconditional action on authored portals, saves the change with the teleport and applies it to the live actor only after commitment. Summoned portals do not inherit graduation. Delayed, conditional and general portal emote processing remain outside this support. See `bace-runtime/tests/portal_saves.rs` and `bace-simulation/src/kernel/portals/traversal/tests.rs`.

The two UDP fixtures start with the academy restriction already cleared on a synthetic saved character. They do not test graduation or the retail UI. Run them in separate processes with the approved local DAT directory and world pack configured. Each server installs the process-wide ACE tables once.

```sh
cargo test -p bace-runtime --lib marketplace_recall_lands -- --ignored
cargo test -p bace-runtime --lib house_recall_lands -- --ignored
```

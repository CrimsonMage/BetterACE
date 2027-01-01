# Player signals from inventory gems

ACE 47edade3 defines this path in `WorldObject_Use.cs` lines 84–124,
`Gem.cs` lines 52–73, `Managers/EmoteManager.cs` lines 326–333 and
1928–1931 under `WorldObjects`, and `Entity/Landblock.cs` lines 985–998.
`WorldObjects/Managers/EnchantmentManager.cs` lines 284–309 and
1209–1220 define the shared cooldown and update to the player.

A scan of the accepted ACE-World 0.9.295 pack finds 16 gem templates
with `UseSendsSignal` (String 51). Their signals match 71
ReceiveLocalSignal rows on 59 templates. All 16 have a cooldown group
(Int 280) and duration (Float 167).

| Group | Seconds | Templates |
|---|---|---|
| 50 | 3 | 40344, 41945 |
| 51 | 10 | 40340, 42490, 42710, 42729, 72745, 72746 |
| 500 | 10 | 43207, 43208, 43209, 43259, 44125, 44126, 44128, 71395 |

A plain Use sends the signal with the authenticated player as emitter.
The Crystal of Spectral Blood (40344) also executes one immediate
Activation DirectBroadcast for that player. Signal gems return before
normal gem consumption. Even a use with no listening NPC starts the
shared cooldown, which expires through the existing registry heartbeat.

The runtime prepares the supported response from the accepted item.
The simulation checks session, ownership, inventory revision, busy state,
ground contact and activation requirements before scheduling a signal.
BetterACE withholds both the broadcast and cooldown when validation or
signal scheduling fails. This avoids partial success for a rejected use.
Same-landblock listeners use accepted cylinder distance and their own
`HearLocalSignals` and `HearLocalSignalsRadius` properties. A matching
listener enters the existing NPC interpreter with the player as target.

Run `cargo test -p bace-simulation --test signal_gems` to check listener
selection, cooldown behavior, item retention and rejected requests. With
`BACE_WORLD_MANIFEST` set, run
`cargo test -p bace-runtime --lib approved_signal_gems -- --ignored`
to check the signals, activation text and cooldown properties of every
emitter. These tests do not verify every subsequent receiver quest,
generated encounter or retail-client effect.

# Player /die

Reference ACE `47edade3`, `Source/ACE.Server/Network/GameAction/Actions/GameActionDie.cs` and `WorldObjects/Player_Death.cs`, lines 294–345. The empty `0x0279` action uses the same authenticated session and reliable sequence as recall commands. The default countdown speaks at 0, 3, 6, 9 and 12 seconds. At 15 seconds the simulation applies the final self blow and submits the ordinary death transaction. Previous damage contributors still determine top damage. No instant-death configuration or NPC OnTalk trigger is implemented here.

The countdown gates recall. Repeated requests and unrelated action interrupts leave the timer alone. The simulation rejects starts while dead, in transit or in an active recall. A new death, session detach, portal transit or teleport epoch change discards an unfinished timer. A health reservation postpones the final blow. Countdown speech uses the local visibility recipient set and the saved player name.

The simulation `player_death/die_tests.rs` cases check all five messages, duplicate requests, a busy recall, session mismatch, reserved health, ordinary fatal damage, detach, portal entry and teleport. The runtime `die_speech_blocks_recall_and_detaches_cleanly_over_udp` case uses a native player, checks chat opcode 0x02BB and WeenieError 0x1D and disconnects before death. These tests do not exercise a stock retail client.

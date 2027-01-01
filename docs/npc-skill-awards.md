# NPC skill rewards

ACE pin `47edade3` in `Source/ACE.Server` supplies the reference. See `WorldObjects/Managers/EmoteManager.cs` for actions 28, 29 and 50, `WorldObjects/Player_Skills.cs` for `AwardSkillXP`, `AwardSkillPoints` and `GrantLevelProportionalSkillXP`, and `WorldObjects/Player_Xp.cs` for earned experience. The NPC awards target the player only, with Emote XP and no fellowship or allegiance split.

* A direct award uses the authored amount.
* Each point uses the remaining XP to the next rank. ACE queues the raises, so repeated points use the same initial gap. BetterACE computes the product once.
* A proportional award uses the entire current rank width with ties-to-even rounding, then applies maximum and minimum limits.

BetterACE limits the award to remaining skill and character capacity. Only XP credited by the reward may be invested. An existing spendable balance survives clipped awards. Untrained and capped skills do not receive XP. Death delays the transaction. The existing NPC receipt holds the exact skill, level, total XP and training credits in a single revision. Projection follows adoption. Secondary level-up effects such as vital refills, sounds and Vitae pool recovery are outside this path.

Tests in `bace-simulation/tests/native_npc/training_credits.rs` use fixed rank thresholds and authored action numbers. They cover point multiplication, rounding, limits, clipped awards, rejected receipts and exactly-once adoption. `bace-runtime/tests/npc_player_effects.rs` checks the saved skill rank, invested XP, unchanged available XP, level and credit counters, and rejection of a changed proposal.

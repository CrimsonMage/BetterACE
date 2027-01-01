# Immediate item speech and Goto

The ACE `47edade3` source is `WorldObjects/Managers/EmoteManager.cs`.
Lines 397–401 select another set by name for Goto. Lines 96–101 skip
AddCharacterTitle with amount zero. Lines 223–235 invoke the instant
spell with the item as caster. Lines 1117–1129 send Say from the item.
`WorldObject_Networking.cs:1376–1407` requires the speaker to have a
physics object and a current landblock. A carried item does not have
that world presence, so it cannot speak through the player's avatar.
The Goto branch still runs.

BetterACE recognizes complete immediate Say and Say followed by one
Goto. The named branch can contain a direct message, the zero-title
no-op or a supported instant protection spell. Missing, delayed,
conditional and longer continuations are excluded. Spell metadata
comes from the verified client table and matching server row. Only a
timed beneficial Life enchantment targeted at the player qualifies.

For an equipment change, independent draws are scoped to the source
revision, item and trigger. The simulation checks the placement change,
source, caster and recipient. The same receipt freezes placement and
the player registry. A cast has its ordinary duration and survives
unwield. The activation message or registry update reaches the owner
only after the equipment transaction commits.

## Checks

The accepted pack test `sword_6385_resolves_say_and_goto_draw_boundaries`
checks both pickup phrases, all three Goto triggers and the exact
single-precision 0.33 and 0.66 thresholds. The private UDP fixture
`sword_6385_wield_cast_and_unwield_text_are_receipt_gated` narrows
the random alternatives to exercise spell 2150 and the direct response
on consecutive changes to a starter wand. It checks the saved caster,
positive duration and persistence after removal. The native parser
tests reject unsupported tails without admitting the Say prefix.

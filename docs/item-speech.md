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

## Ownership changes

For ground and external storage transfers, the simulation checks the
ownership transition and reserves the actor's registry with the item.
Freezing reselects the exact script from the held source using the
original draws. The saved item, caster, actor revision and timed spell
share the same receipt. An internal rearrangement or split has no such
trigger. A storage deposit or pickup has no world speaker. After a
ground drop, the owner and nearby observers can hear the item itself.

ACE `Network/GameMessages/Messages/GameMessageHearSpeech.cs` writes
text, speaker, object ID and chat type to the UI queue. The private UDP
test `sword_6385_drop_speaks_from_ground_item_and_saves_the_same_cast`
checks opcode 0x02BB, item ID, Emote chat type, saved spell 2150 and
placement on a starter item with the real test sword script. Pickup
must leave the item silent. The simulation regression
`rejected_or_changed_drop_receipt_cannot_publish_a_timed_item_spell`
exercises a mismatched receipt followed by rejection. These are
protocol and storage checks without a running retail client.

Run each ignored UDP fixture in its own test process because startup
installs the ACE treasure tables once per process.

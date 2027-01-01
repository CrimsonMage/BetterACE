# Barber services

## Source and inputs

The baseline is ACE `47edade3`. See
[EmoteManager](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Managers/EmoteManager.cs#L1281-L1285),
[GameEventStartBarber](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/Network/GameEvent/Events/GameEventStartBarber.cs),
[Player_Character](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player_Character.cs#L395-L771)
and [SetupConst](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Entity/Enum/SetupConst.cs).

The approved ACE-World 0.9.295 data has four StartBarber actions on Ealdred
(42720), Nawaf (42721), Haruko (42722) and Bertrand (42723). Their initial
category 1 hand-in asks a question. The `MMDyesno` success branch turns toward
the player, takes one MMD note (20630), delivers a line and opens the barber.
The existing inventory receipt controls continuation. FinishBarber charges
nothing. Declining the prompt does not open the window.

## Ownership

The simulation captures the entered character binding when the NPC executes
action 101. The runtime checks the same binding at delivery. StartBarber
(0x0075) uses the session event sequence on UIQueue. Its payload and that of
FinishBarber (0x0311) are each sixteen little-endian 32-bit words. A window
belongs to one authenticated session and character and admits one finish
attempt. Character selection and disconnect clear the permission.

One bounded cold job prepares a candidate against the approved CharGen,
palette sets, clothing and setup assets. Character rules require the current
heritage and gender, exact old and new texture pairs, the correct bald eye
strip, permitted palettes and a compatible setup. The reserved option must
be zero and the bound option must be a bit. This is stricter than independently
checking old and new IDs or ignoring suffix bytes. The Empyrean motion resource
is derived from gender and bound state. Changes to setup or motion must pass
the ordinary avatar asset preparation before submission.

The authenticated UI command updates the character revision. The routine
save owner retains the appearance in existing player data IDs and the two
hair texture fields. The window itself is transient. An accepted change uses
ObjDescEvent (0xF625) for the player and known observers. The updated model
also replaces the retained visibility description for future observers.
The actor's pose and movement counters are untouched.

## Evidence and limits

- `bace-wire` checks the full event and action layout against a manually
  transcribed ACE vector, including truncated, excess and mismatched input.
- `bace-replication` checks the optional private motion packet, the appearance
  packet and sequence rollback on an invalid model.
- `bace-character/tests/factory.rs` checks all fourteen resource slots, spliced
  face pairs, bald eyes, unauthorized heritage setups and the four Empyrean
  motion choices.
- The `native_npc` inventory suite checks that the private action waits for
  the payment receipt and targets only the paying character's binding.
- `bace-runtime` checks one-shot permission, session replacement and character
  reselection. The opt-in `holtburg_barber_mmd_confirmation_updates_model_and_survives_save`
  test requires approved DATs, the accepted world pack and SQLite. Its private
  overlay runs Ealdred's authored script on the nearby Holtburg fixture NPC.
  The UDP client offers a note, confirms the charge, submits a new eye color,
  replays an old finish and checks the resulting model and saved player.

Live retail rendering, multi-client animation and alternative body-style
appearance require separate qualification. The avatar's currently admitted
server physics and movement assets remain active until world re-entry.

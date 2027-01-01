# Passive pets that cast on their owner

The pinned ACE-World 0.9.295 pack has 13 `PetCastSpellOnOwner` actions,
all on WeenieType 69. Each template is referenced by a PetDevice. GDLEnhanced
353cbab5 lists action 73 in `Source/PhatSDK/GameEnums.h` and
`Source/PhatSDK/Qualities.cpp`, with no matching interpreter case.
ACE 47edade3 supplies the behavior.

- `WorldObjects/Pet.cs` assigns the owner before entering the world.
- `WorldObjects/Managers/EmoteManager.cs` lines 621–637, 1078–1085 and
  1266 onward check the source quest, cast on `P_PetOwner` and stamp the
  source quest. A script's target cannot identify the owner.
- `WorldObjects/WorldObject_Magic.cs` lines 32–59 apply the instant spell.

## Trade golems

The twelve golems check a Ready HeartBeat every five seconds. The
`PetGolemCastSpellOnOwner` quest allows another cast after 30 seconds.
The skill sequence within each group is Alchemy, Cooking, Fletching and
Lockpick.

| Tier | Spell IDs | Bonus | Duration |
|---|---|---|---|
| Artisan | 4047–4050 | 30 | 30 seconds |
| Master | 4051–4054 | 20 | 30 seconds |
| Journeyman | 4055–4058 | 10 | 30 seconds |

The cold pet preparer resolves the spell against the same generation as
the summon and the approved Portal DAT. It accepts the deterministic
Ready, InqMyQuest, QuestFailure, owner cast and StampMyQuest chain.
The transient pet owner holds that source's timer until dismissal.
The initial heartbeat uses the native NPC timing spread.

The summon receipt must succeed first. At cast time, the player binding,
active device and active pet must still agree. The cast uses the pet's
identifier, no player mana or components and no combatant registration.
The ordinary magic owner applies stacking, skill refresh, expiry and
private registry updates. A reserved registry or full output queue cannot
advance the quest stamp. Stowing stops new casts immediately and leaves
the existing timed spell to expire.

The `passive_pets` integration tests check malformed scripts, receipt
ordering, the skill modifier, owner selection, reapplication and stowing.
Run the ignored runtime test
`approved_passive_devices_resolve_their_actual_owner_enchantments` with
`BACE_WORLD_MANIFEST` and `BACE_DAT_DIRECTORY` to check the thirteen device
links and the quest timer against approved data. This does not cover custom
pet scripts, visual effects or retail-client playback.

## Mouf

Igloo (46023) summons Mouf (46024). Its only owner cast follows Give
of item 4721 and DirectBroadcast. The approved Protection of Mouf spell
(5973) applies a 0.85 cold damage multiplier for 5,400 seconds.

ACE 47edade3 `WorldObjects/Player_Inventory.cs` lines 3190–3259 and
3380–3441 check the requested stack amount, then take just one unit for
a matching Give with AllowGive and without AiAcceptEverything. The
server authenticates the pet, giver, inventory revision and quantity,
and checks the accepted body cylinders with the use radius from
`WorldObjects/WorldObject_Use.cs` lines 47–50. The item change and
enchantment use the existing item and player receipt together. A rejected
proposal consumes nothing. Success sends the stack or removal, burden,
Give message, ReceiveItem sound, authored broadcast and registry update.

ACE `Player_Inventory.cs` lines 3238–3257 start the MoveTo chain before
GiveObjectToNPC. If the owner is out of range, the server walks toward
the pet. The simulation rechecks the owner's session and teleport epoch,
the pet's device revision and the cookie stack before proposing a debit.
Manual movement, a validated jump, a lost target or a cancelled request
stops the approach. Only the matching poll can complete it.

The giver must currently own the pet. Third-party gifts would require
reserving both characters and
publishing the enchantment to the owner independently of the giver.
The Mouf integration cases cover proximity, ownership, dismissal, invalid
stacks, walking into range, a mismatched poll, stowing during approach,
cancellation, concurrent requests, rollback, duplicate receipt and buff duration.

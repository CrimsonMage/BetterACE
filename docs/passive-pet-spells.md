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
`approved_golem_devices_resolve_their_actual_owner_enchantments` with
`BACE_WORLD_MANIFEST` and `BACE_DAT_DIRECTORY` to check the twelve device
links and the quest timer against approved data. This does not cover custom
pet scripts, visual effects or retail-client playback.

The thirteenth row is a Give response on Mouf. It needs a separate item
receipt and is outside the heartbeat path.

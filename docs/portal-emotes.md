# Portal emotes

The baseline is ACEmulator/ACE `47edade3`. See
`Source/ACE.Server/WorldObjects/Portal.cs` for OnCollideObject,
CheckUseRequirements and the callback in ActOnUse,
`WorldObject_Use.cs` for OnActivate, and
`Managers/EmoteManager.cs` for OnUse and OnPortal.

Explicit Use and movement contacts share the same authoritative traversal.
The accepted pack surveyed here includes 61 Portal sets and 44 Use sets
on 104 type-7 templates. WCID 22188 has both. A Use set requires a Use
activation response. For example, neighboring WCIDs 24003 and 24004 both
carry a category-7 set and a CastSpell-only response (4096). Neither has
a spell DID. ACE Portal.OnCastSpell falls back to ActOnUse without
executing the Use emote, so these portals leave their Use text silent.

* The placed anchor must still match, and movement, restrictions and
  destination checks run before the Use set. A traversal remembers whether
  it already started this category. Native quest proposals keep the normal
  character and NPC receipt path.
* A successful traversal carries the selected source and player into its
  pending operation. The source stays reserved until the callback can enter
  the native VM. Portal executes after both a matching durable receipt and
  physical teleport. Rejection and death cancel the callback. An occupied
  VM retains the completion without moving the player a second time.
* The Use and Portal actions are separate, as in ACE. An already committed
  Use action survives a later unsuccessful portal operation. Pending
  callbacks are transient, like the existing physical transition. This
  change adds no crash-replay guarantee between the committed teleport and
  a later NPC transaction.

The simulation traversal tests cover geometry-driven entry, explicit
activation, rejected receipts, private effects and quest durability.
The opt-in authenticated portal test exercises the ordinary ingress and
reliable UDP projection with authored WCID 12293 and
37514 action sets on temporary test portals. The on-disk content and
upstream checkouts are unchanged. This does not verify every downstream
script action or retail-client playback.

### Olthoi portal restrictions

ACE 47edade3 `Player.cs` line 171 and `HeritageGroup.cs` lines 17–18
identify Olthoi and OlthoiAcid by heritage 12 and 13. The login policy
uses this same classification for `Portal.cs` lines 93 and 209–218,
including Gateway 1955. The runtime test
`login_heritage_controls_olthoi_portals_and_gateways` checks both masks,
the gateway and an unrestricted portal for heritages 11 through 14.

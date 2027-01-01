# House finder, guest removal and hidden hooks

The comparison baseline is ACEmulator/ACE at `47edade3`, under
`Source/ACE.Server`. See `HouseList.GetAvailableLocations`,
`Player_House.HandleActionListAvailable`, `HandleActionBoot`,
`HandleActionBootAll`, `House.OnProperty`, `House.BootAll`,
`Entity/PositionExtensions.GetOutdoorCell`, `WorldObjects/Hook.cs`,
`WorldObjects/Hooker.cs` and `WorldObjects/Managers/EmoteManager.cs`.

* The runtime finder builds a bounded index off the simulation thread from
  the accepted pack generation. Each list request deducts occupied root IDs
  from an indexed SQLite snapshot, including owners who are offline. Counts
  represent residences, while map cells are unique. The apartment UDP test
  exercises purchase and abandonment. The catalog test checks all four types.
* The simulation checks current ownership and occupancy. Characters sharing
  the owner's account are protected even on a request to remove everyone.
  Apartment removal requires the exact cell. Outdoor removal checks the
  property's outdoor cell. A linked boot spot in the same block supplies
  the destination. The ordinary portal transition has to complete before
  feedback is published. Additional plots, linked dungeons, automatic entry
  enforcement and visitor notifications remain unsupported.
* Hidden hooks resolve the mounted item using current house, hook and item
  identities and revisions. The viewer never receives the storage inventory.
  Supported uses cover book inspection and a restricted Hooker program,
  including mansion restrictions, probabilistic Use and Goto selection,
  one immediate spell, motion, sound and private text. Unsupported actions
  and delayed or multiple casts reject the program before execution.

Regression coverage includes simulation property geometry, protected accounts,
hook selection and rejection of partial programs, SQLite occupied-root queries,
and the opt-in authenticated runtime tests
`authenticated_dwelling_purchase_rent_and_renewal` and
`authenticated_owned_storage_and_floor_hook`. These exercise listing, offline
guest and empty-house responses, storage and hook placement. Live guest
transit and hidden-hook activation have no end-to-end retail client proof.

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
  the destination. Permission revocations can schedule the same portal
  transition after commit. An unavailable destination or busy transition
  leaves the permission change in effect and reports the travel problem
  separately. Roommates remain protected. See [dwelling access](housing-permissions.md)
  for guest notices and restricted cell checks. Additional plots and linked
  dungeons remain unsupported.
* Hidden hooks resolve the mounted item using current house, hook and item
  identities and revisions. The viewer never receives the storage inventory.
  `Book.ActOnUse` uses ordinary item requirements and returns the book GUID.
  `Hooker.CheckUseRequirements` also requires public
  access, an owner account, a personal guest grant or an explicit monarchy
  grant. The simulation supports a restricted Hooker program,
  including mansion restrictions, probabilistic Use and Goto selection,
  one immediate spell, motion, sound and private text. Unsupported actions
  and delayed or multiple casts reject the program before execution. Olthoi
  cannot activate mounted items. A temporary world service handoff defers
  lookup until the region owner returns.

## Reading mounted books

ACE `WorldObjects/Player_Book.cs` (`ReadBook` and `ReadBookPage`) uses
`Player_Inventory.FindObject` with `LastUsedHook`. After a successful use,
BetterACE retains one read reference per session slot. A `BookData` or
`BookPageData` request must match the same entered character, session and
book GUID. The server rechecks range, obstruction, visibility, house access
generation, mounted item revision and custody before replying. Using a
different mounted item replaces that reference. A stale request cannot open
the hook as a container or trigger a replacement item.

Mounted books are read-only in BetterACE. The inventory writer requires a
carried item for page edits and inscriptions. This is a deliberate restriction
compared to ACE's use of `LastUsedHook` for some page mutations.

## Verification

Regression coverage includes simulation property geometry, protected accounts,
hook selection and rejection of partial programs, SQLite occupied-root queries,
and the opt-in authenticated runtime tests
`authenticated_dwelling_purchase_rent_and_renewal` and
`authenticated_owned_storage_and_floor_hook`. These exercise listing, offline
guest and empty-house responses, storage and hook placement.
`authenticated_guest_permissions_and_mounted_soundmaker` checks two sessions,
including owner and guest activation, sound anchored at the hook and no
item disclosure to the guest. Removing the guest checks the teleport message,
landing position at a linked boot spot and the visitor notification.
The opt-in `authenticated_mounted_book_reads_pages_and_rejects_edits` fixture
places a two-page book on a floor hook, requests its second page and checks
rejection before use and after the owner makes hooks visible. Unit tests in
`housing/books.rs` cover session reuse, replacement items and stale revisions.
These are protocol tests. Retail client rendering remains unverified.

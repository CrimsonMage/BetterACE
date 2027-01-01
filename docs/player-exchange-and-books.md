# Player exchange and writing

BetterACE uses official ACE at `47edade3bd3f6044b676d4eb877c4965c7eda62b`.
The relevant source files under `Source/ACE.Server` are
`WorldObjects/Player_Inventory.cs` (GiveObjecttoPlayer and
HandleActionSetInscription), `WorldObjects/Player_Trade.cs`,
`WorldObjects/Book.cs`, `WorldObjects/Player_Book.cs` and the corresponding
`Network/GameEvent/Events/GameEventBook*Response.cs` serializers.
`TradeManager.cpp` in the pinned GDLEnhanced checkout supplies the additional
one metre surface-distance check. ACE's move-to approach remains unsupported.
Players need to be in reach and have an unobstructed path when they give or
negotiate.

## Ownership

The authenticated sender selects a visible entered player. NPC give actions
remain with the NPC owner. The simulation rechecks current
identity bindings, reach, life and portal state. It reads the recipient's
AllowGive or IgnoreAllTradeRequests option and requires peace mode for trades.
A gift can be one full object or part of a stack. A split uses a new factory
identity and preserves a positive remainder. The source object stays on the
sender until commit.

The economy owner retains two independent acceptances and up to 32 offers
per party. An attempted addition clears both acceptances before the item
check, including a refusal for attunement (`Player_Trade.cs` 121–143).
The offering player alone gets the transient message followed by
TradeFailure with error 0x426. Existing offers remain in place. See
`bace-economy/tests/exchange.rs` and the two-player UDP regression in
`game_runtime/tests/entered/exchange/attunement.rs`. Closing, declining
and resetting use the authenticated pair. No acceptance flag or initiator
identity in the client's payload can authorize the other player. The simulation
marks offered inventory unavailable for conflicting operations. During final
acceptance it rechecks each offered identity, revision and amount, and
replaces those temporary flags with the complete placement reservation.
Invalid ownership, attunement, active pets, forbidden quest items, duplicates,
overburden and capacity violations reject the operation. Equipped items and
nonempty packs are unsupported for transfer. Empty packs use the pack lane.

The adapter holds a single bounded pending exchange. Trade-only descriptions
are sent to the partner and removed on cancellation. An idle negotiation is
checked periodically, including after disconnection. Final acceptance and
gifts use the same placement journal as other inventory changes, including
both character leases, exact placement versions, item ancestry, affected
slots and one operation ID. Uncertain outcomes retry only that immutable
operation. The simulation receives the exact commit receipt before either
client gets success. The online item graph then adopts the new versions.
No second copy of a live bag, temporary world drop or client-directed escrow
is created. Independent network queues may be received at different times.

## Books

BookData, BookPageData and Use read owned books. An authorized hidden housing
hook can also supply its book to the same serializer, including page text.
Direct edits and later independent page requests for hook contents are
unsupported. Writes require a carried item and a current item revision.
Page count, authored character limits, page index, author and inscription
permissions are checked before freezing a V5 item row. Authored IgnoreAuthor
allows a new author. Sentinel and admin access can override authorship on
owned items. BetterACE requires the recorded character, name and account
on regular edits and deletions. Scribe removal clears all four metadata
fields. The runtime bounds requests to 4096 bytes of input text and books
to 1024 pages, preflights readability, and reports unsuccessful page writes
as failures. Page responses always use the masked account strings. No client
receives another account's login. As in ACE, successful SetInscription has
no direct acknowledgement.

## Evidence

- `bace-wire/tests/book_output.rs` contains hand-transcribed ACE event vectors,
  including String16L, inline text, flags, padding and redacted account
  values. `book_vectors.rs` covers the input layout and malformed requests.
  The existing inventory codec oracle covers give and trade packet layouts.
- `bace-economy/tests/exchange.rs` and `bace-inventory/tests/{exchange,books}.rs`
  cover pair fencing, consent, quantity conservation, full bags, stale offers,
  receiver burden, scribe permissions and text limits.
- With an approved native world manifest and matching DAT directory, run
  each fixture in its own process because the fixture installs process-wide
  treasure tables once. Run both `cargo test -p bace-runtime --lib two_players_gift_and_trade -- --ignored`
  and `cargo test -p bace-runtime --lib native_blank_book_and_inscription -- --ignored`.
  The two authenticated UDP fixtures use disposable databases. They check
  gifts and trade across independent sessions, visible objects and inventory
  receipts, partner disconnection, and the native blank book WCID 364 across
  page changes and an inscription. They inspect actual SQLite snapshots.
  These are synthetic UDP sessions. Stock client playback remains unverified.

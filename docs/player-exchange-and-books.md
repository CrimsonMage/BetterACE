# Player exchange and writing

BetterACE uses official ACE at `47edade3bd3f6044b676d4eb877c4965c7eda62b`.
The relevant source files under `Source/ACE.Server` are
`WorldObjects/Player_Inventory.cs` (GiveObjecttoPlayer and
HandleActionSetInscription), `WorldObjects/Player_Trade.cs`,
`WorldObjects/Book.cs`, `WorldObjects/Player_Book.cs` and the corresponding
`Network/GameEvent/Events/GameEventBook*Response.cs` serializers.
`TradeManager.cpp` in the pinned GDLEnhanced checkout supplies the additional
one metre surface-distance check. Give approaches the recipient.
Both giving and negotiation require live reach and an unobstructed path.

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
overburden and capacity violations reject the operation. Empty and loaded packs
use the pack lane.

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

## Loaded bags

Dragging a loaded bag into the retail trade window offers the individual
items. The sender keeps the bag. The indexed client source at `da50a013`,
`gmSecureTradeUI.cpp` 1093–1146 and 1259–1261, walks the item list and
`ClientTradeSystem.cpp` 87–89 sends AddToTrade for each item. An empty bag
can itself be offered. ACE `GameActionAddToTrade.cs` 6–12 passes each ID
to `Player_Trade.cs` 116–175. The server never expands those offers a
second time. The opt-in UDP regression
`retail_bag_drag_offers_both_stacks_and_keeps_the_pack` replays two item
IDs and checks both previews, the retained bag and both saved stacks.

A gift or an explicit offer naming the bag itself transfers the whole
bag (ACE `Player_Inventory.cs` 3260–3375 and `Player_Trade.cs` 116–178
and 218–282). Such an offer uses one slot. The contents retain their IDs,
parents, stack sizes and internal slots. BetterACE records each descendant's revision, parent, slot, lane
and quantity when the offer is made. The simulation checks the complete
tree again on acceptance. Reset, cancellation and disconnect release all
offer reservations. An active pet device in a bag blocks the transfer just
as it does when offered directly.

The two leases and changed item rows must fit in the 1,024-participant
placement limit. The final inventory of each player is limited to 1,023
items. ACE checks available space before removing outgoing offers
(`Container.cs` 411–464). BetterACE retains its atomic swap rule, crediting
outgoing space and burden when both final inventories fit.

Only the root is previewed. Before saving, a blocking worker validates the
private descriptions against the proposed rows. On commit the recipient
gets the root, ViewContents in placement order, the child descriptions
and the root ContainId. Both players receive burden and any changed coin
total. See `Player_Inventory.cs` 90–114, `GameEventViewContents.cs` 10–26
and `Player_Commerce.cs` 319–333. The old owner drops the sequence state
for the entire tree.

The inventory, economy and simulation exchange tests exercise changed
membership, overlapping offers, restrictions, full pack swaps, capacity
and release. The opt-in UDP test
`loaded_bag_gift_then_trade_back_preserves_children_and_private_views`
checks both owners, preview privacy, reset, child movement while reserved,
and SQLite placement for a bag containing 100 Pyreals.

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

## Login balances and default-stock purchases

ACE Player.cs lines 123–126 loads possessions before UpdateCoinValue.
Container.cs lines 167–191 and Creature_Equipment.cs line 42 add carried
and equipped burden. BetterACE counts each loaded inventory row once,
including items inside packs. Player_Commerce.cs lines 319–333 sums Value
on Coin objects. A default-stock purchase checks that sum against the
actual debit even when the previous player save predates a transfer.
See the SQLite reload in bace-runtime/tests/game_login.rs and the stale
balance test in game_runtime/vendors/buy_freezing.rs.

## Enchanting transferred gear

ACE Player_Magic.cs lines 237–250, 427–466 and 1004–1025 checks target
type, ownership and enchantability. It does not require the caster to
qualify to equip a carried weapon. WorldObject_Weapon.cs line 532 excludes
ResistMagic of 9999 or higher before spending mana. The item target
simulation tests cover both sides of this threshold, a carried item
with a failed wield check, foreign items and mismatched target types.

## Live registration after an exchange

The placement receipt moves the same items described in ACE
Player_Inventory.cs lines 3329–3344 and Player_Trade.cs lines 238–265.
BetterACE transfers each existing equipment mana and progression record
with its item, including set spell targets. It leaves unrelated slot
changes with the original owner. The opt-in UDP replay
`gift_recipient_wields_packed_wand_then_reenters_with_donor_online`
checks the received wand through re-entry. The loaded bag trade replay
also verifies that a refused stale addition cancels prior consent.

## Negotiation feedback

ACE `Player_Trade.cs` lines 32–45, 188–231 and 307–427 distinguish
the accepting character, the trade partner and the player whose capacity
or busy state prevents the trade. Both clients receive the decline text.
Combat ends the negotiation. Final busy, burden and slot failures clear
the offers and both acceptances. BetterACE checks the resulting inventory
after the exchange, including the space freed by outgoing objects.
The final acceptance and transfer messages wait for the durable receipt.

The authenticated `two_players_gift_and_trade` test checks both views
and the saved transfer. The simulation test
`loaded_trade_feedback_counts_pack_lane_and_descendant_burden_for_either_party`
checks a bag's slot and its children's weight on both sides. The runtime
test `final_trade_failure_messages_address_the_blocked_party` checks the
two forms of each message.

## Walking and worn equipment

ACE `Player_Inventory.cs` lines 3238–3257 and 3281–3285 move the giver and
reject player gifts involving an Olthoi. BetterACE checks both sessions,
the item revision, life, reach and the path again at arrival. Manual movement
cancels the approach. Failed approaches never submit an inventory write.

ACE `Player_Trade.cs` lines 130–166 and 237–254 and `Player_Inventory.cs`
lines 3555–3606 allow worn items to be offered directly. A partial stack
stays equipped and the recipient gets a new stack. The whole-item path
uses `TryDequipObjectWithNetworking` lines 396–450 and
`Creature_Equipment.cs` lines 430–459. BetterACE prepares each wearer's
effects, remaining combat profile and appearance against the held revision.
Both participants share the original placement transaction. A reset or a
rejected save leaves the equipment in place.

The inventory test `worn_stack_only_leaves_the_wielder_on_whole_transfer`
covers nine of ten arrows. Simulation tests under
`kernel/inventory_commands/exchange` cover cancellation under output
pressure, partial-stack effects and rollback with two wearers. Run the
authenticated runtime tests below individually with the accepted pack and
approved DATs. Each fixture installs process-wide treasure tables.

- `player_give_walks_to_recipient_and_manual_control_cancels_before_transfer`
- `olthoi_gift_refusal_applies_to_sender_and_receiver`
- `direct_equipped_give_then_equipped_trade_back`

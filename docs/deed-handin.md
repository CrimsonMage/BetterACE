# Returning a house deed

In ACEmulator/ACE `47edade3`, `Player_Inventory.cs:3417–3472` checks
Give and Refuse emotes before considering an unhandled deed. A Sticky
deed bypasses automatic consumption. If both AllowGive (Bool8) and
AiAcceptEverything (Bool79) are true, the hand-in invokes the house
owner’s abandonment action. The accepted WCID 9549 is WeenieType.Deed
(54), Attuned 2 and Bonded 1. Aluvian Town Crier 5772 has both flags.
The Slumlord role by itself confers no authority to accept deeds.

`Player_House.cs:150–185,466–539` grants a deed on purchase, restricts
abandonment to the direct character owner and removes WCID 9549 on release.
BetterACE limits removal to a verified deed for the current purchase.

## Purchase identity

A new deed records HouseOwner (IID32), House (IID33) and
HousePurchaseTimestamp (Int199). These are existing properties on the
durable item. The comparison uses the house's purchase time because
apartment purchases are exempt from the character purchase cooldown.
The house retains its last purchase time through vacancy. A subsequent
purchase needs a strictly later second, including for apartments, so a
same-second resale or a rolled-back clock cannot make a stale deed current.

The explicit abandonment command still works when a current deed is absent.
It leaves unrelated and unbound legacy items alone. A hand-in requires a
single matching unequipped item from the owner's inventory. Stale, ambiguous,
missing or unverified evidence cannot authorize release. Explicit matching
NPC Give and Refuse scripts continue through the normal NPC path.

## Settlement

The NPC fallback uses the same housing reservation as the explicit command.
The simulation checks live NPC availability, flags, range, character
ownership and the submitted item revision. A matching deed becomes one
exact inventory debit. The freeze step rechecks the captured row against
the same house and purchase before writing the house, character and
inventory in one operation. Only the paired housing and inventory receipts
adopt the release. Abandonment clears access and invalidates old storage
views. The existing policy retains stored contents.

## Tests

- `bace-housing/tests/lifecycle.rs` covers direct ownership, a single exact
  debit and successive purchase times.
- `bace-runtime/src/game_runtime/housing/tests.rs` exercises the authenticated
  command and deed hand-in with SQLite, approved DATs and accepted templates.
  The Town Crier fixture supplies a test position and use radius. The test
  checks an invalid amount, stale purchase evidence and the final house and
  deed rows.

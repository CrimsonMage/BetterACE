# Chess

## Match rules

The first player takes white drudges. A second player or the optional computer
takes black mosswarts. White moves first. A player can offer or retract a draw.
Both players must have a current offer to agree. Resigning before the second seat
fills cancels the match. Resigning during play gives the opponent the win.
The pinned `MovePassDelayed` handler is empty, so passing cannot skip a turn.

`bace-activities` keeps only the current board and match state. Each candidate
move runs against a fixed-size copy and commits only after validation. Both
players and the computer use the same move rules. Castling moves both pieces,
en passant removes the pawn from its actual square, and reaching the back rank
promotes a pawn to a queen. AC has no underpromotion selection.

The computer uses ACE's single-turn material and position evaluation, with
integer half points for the original tables. It uses the same piece traversal
and tie order as the simple AI. The optional opponent takes the second seat
with GUID zero. Rank adjustments use a starting rank of 1400, a factor of 50
and nearest-even rounding. Draws and cancellations leave ranks unchanged.

## Source and checks

The reference is [ACEmulator/ACE at 47edade3](https://github.com/ACEmulator/ACE/tree/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/Entity/Chess).
`ChessLogic.cs`, `Chess.cs` and `Pieces/` supply the rules and AI evaluation.
`ChessMatch.cs` supplies seats, resignations, draw offers, board offsets, AI
selection and rating changes. ACE credits Anahera for the port and the Chess
Programming Wiki for the piece-square tables. `WorldObjects/Game.cs` sets the
use radius. The pinned Patches v0.9.295 GamePiece templates are 14342–14347
and 14404–14409, in pawn, rook, knight, bishop, queen, king order.

[The differential test](../crates/gameplay/bace-activities/tests/chess_oracle.rs)
checks 77 move attempts and the resulting boards, all 20 opening replies by the
simple AI, and 14 rank updates. The generator compiles the original C# logic and
the scoring expressions from the pinned Git objects. It supplies synthetic game
inputs and isolates ranking from player lookup and persistence. Use a local ACE
checkout containing the pinned revision and .NET 10 to regenerate.

```sh
python3 crates/gameplay/bace-activities/oracle/generate.py --source .reference/ACE-pinned
cargo test -p bace-activities
```

[Rule regressions](../crates/gameplay/bace-activities/tests/chess.rs) also cover
intentional corrections. Duplicate seats and impersonating the computer are
rejected. The server rejects self-check, checks attacks on empty castling transit
squares and revokes rights when the original rook is captured. It tests legal
replies before declaring checkmate or a forced stalemate. This avoids leaving a
match active after the last legal move. Computer trials cannot alter the live
board or its castling rights. These cases can differ from ACE's pseudo-legal
move and undo paths. Automatic repetition and fifty-move claims are unsupported.

## Playing at a board

Use a visible board to approach it, or send the client's chess join action.
The simulation checks the session, shared visibility and 6.5 m use range,
including after loading the pieces. Leaving the 40 m area or disconnecting
ends participation. Matches are temporary. The character save holds rating,
games, wins and losses in integer properties 181 through 184.

By default another player takes the second seat. A host can set
`chess_ai_delay_seconds = 30` under `[world]` to let a computer join an
unfilled seat after 30 seconds. Zero disables the computer. The simulation
admits at most 128 boards and computes at most one computer reply per tick.

[Wire tests](../crates/network/bace-wire/tests/chess.rs) check the five
GameAction layouts and six GameEvent layouts against pinned ACE. The
[Holtburg replay](../crates/application/bace-runtime/src/game_runtime/tests/entered/chess.rs)
uses two authenticated UDP sessions, checks both sets of pieces, exercises
moves, draw offers and resignation, then checks the saved scores. With the
approved DAT directory and active world manifest set, run

```sh
cargo test -p bace-runtime --lib two_players_play_chess_at_holtburg_and_save_scores -- --ignored
```

Pieces use normal visibility and move directly to the accepted squares.
The server does not animate walking or combat between pieces. Retail client
rendering and timing still need a live playthrough.

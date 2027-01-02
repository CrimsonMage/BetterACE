// Synthetic position driver. The compiler reads official gameplay logic from Git.
using System;
using ACE.Entity;
using ACE.Entity.Enum;
using ACE.Server.Entity.Chess;

static class Program
{
    // RANK_METHODS

    static void Ranks(int rank, int opRank, uint winner)
    {
        var playerGuid = new ObjectGuid(0);
        var winnerGuid = new ObjectGuid(winner);
        // RANK_DELTA
        Console.WriteLine($"ranks {rank} {opRank} {winner} {rank + delta} {opRank - delta}");
    }

    static string Board(ChessLogic logic)
    {
        var squares = new string('.', 64).ToCharArray();
        logic.WalkPieces(p => {
            var symbol = ".PRNBQK"[(int)p.Type];
            squares[p.Coord.Offset] = p.Color == ChessColor.White ? symbol : char.ToLowerInvariant(symbol);
        });
        return new string(squares);
    }

    static void Move(ChessLogic logic, ChessColor side, ChessPieceCoord from, ChessPieceCoord to)
    {
        var code = logic.DoMove(side, from, to);
        Console.WriteLine($"move {(int)side} {from.X} {from.Y} {to.X} {to.Y} {(int)code} {Board(logic)}");
    }

    static ChessLogic Game(string moves, bool ai = false)
    {
        var logic = new ChessLogic();
        Console.WriteLine(ai ? "start ai" : "start");
        foreach (var m in moves.Split(' ', StringSplitOptions.RemoveEmptyEntries))
        {
            Move(logic, logic.Turn, new ChessPieceCoord(m[0] - 'a', m[1] - '1'),
                 new ChessPieceCoord(m[2] - 'a', m[3] - '1'));
        }
        return logic;
    }

    static void Main()
    {
        var invalid = Game("a2a5 e7e5 a3a4 b1d2 a1a3");
        Move(invalid, ChessColor.Black, new ChessPieceCoord(0, 6), new ChessPieceCoord(0, 5));
        Move(invalid, ChessColor.White, new ChessPieceCoord(int.MinValue, 0), new ChessPieceCoord(0, 5));
        Move(invalid, ChessColor.White, new ChessPieceCoord(0, 1), new ChessPieceCoord(0, int.MaxValue));
        Game("e2e4 f7f6 d1h5 g7g6 h5e2");
        Game("e2e4 d7d5 e4d5 d8d5 b1c3");
        Game("e2e4 a7a5 e4e5 d7d5 e5d6");
        Game("a2a3 e7e5 a3a4 e5e4 d2d4 e4d3");
        Game("a2a4 h7h5 a4a5 h5h4 a5a6 h4h3 a6b7 h3g2 b7a8 g2h1");
        Game("e2e4 e7e5 g1f3 g8f6 f1e2 f8e7 e1g1 e8g8");
        Game("d2d4 d7d5 c1f4 c8f5 d1d2 d8d7 b1c3 b8c6 e1c1 e8c8");
        foreach (var first in "a2a3 a2a4 b2b3 b2b4 c2c3 c2c4 d2d3 d2d4 e2e3 e2e4 f2f3 f2f4 g2g3 g2g4 h2h3 h2h4 b1a3 b1c3 g1f3 g1h3".Split(' '))
        {
            var logic = Game(first, true);
            ChessPieceCoord from = null, to = null;
            var result = logic.AsyncCalculateAiSimpleMove(new ChessAiAsyncTurnKey(), ref from, ref to);
            Console.WriteLine($"ai 1 {from.X} {from.Y} {to.X} {to.Y} {(int)result} {Board(logic)}");
        }
        foreach (var black in new[] { 800, 1100, 1399, 1400, 1500, 1795, 2010 })
            foreach (uint winner in new uint[] { 0, 1 })
                Ranks(1400, black, winner);
    }
}

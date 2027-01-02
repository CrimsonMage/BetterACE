#!/usr/bin/env python3
"""Build the official pinned ChessLogic in isolation from the server and its database."""
import argparse
from pathlib import Path
import subprocess
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[4]
CRATE = Path(__file__).resolve().parents[1]
PIN = tomllib.loads((ROOT / 'docs/baselines.toml').read_text())['ace']['commit']
CHESS = 'Source/ACE.Server/Entity/Chess/'
SOURCES = [
    'Source/ACE.Common/ThreadSafeRandom.cs',
    'Source/ACE.Entity/ObjectGuid.cs',
    *('Source/ACE.Entity/Enum/Chess' + name + '.cs' for name in
      ['Color', 'MoveFlag', 'MoveResult', 'PieceType']),
    *(CHESS + name + '.cs' for name in
      ['Chess', 'ChessAiAsyncTurnKey', 'ChessLogic', 'ChessMove', 'ChessPieceCoord', 'RookCastleFlag']),
    *(CHESS + 'Pieces/' + name + 'Piece.cs' for name in
      ['Base', 'Pawn', 'Rook', 'Knight', 'Bishop', 'Queen', 'King']),
]


def generate(source, dotnet):
    def read(path):
        # Use immutable Git objects even if the working checkout has local changes.
        return subprocess.check_output(['git', '-C', source, 'show', f'{PIN}:{path}'])

    with tempfile.TemporaryDirectory() as build:
        root = Path(build)
        for path in SOURCES:
            (root / Path(path).name).write_bytes(read(path))
        # Compile the exact expectation and rounding expressions without PlayerManager/SQL.
        match = read(CHESS + 'ChessMatch.cs').decode('utf-8-sig')
        factor = match[match.index('public const int RankFactor'):].split(';', 1)[0] + ';'
        expectation = match[match.index('public static double ExpectationToWin'):].split('}', 1)[0] + '}'
        delta = match[match.index('var chance = ExpectationToWin'):match.index('player.SetProperty(PropertyInt.ChessRank')]
        harness = (CRATE / 'oracle' / 'Program.cs').read_text()
        (root / 'Program.cs').write_text(harness.replace('// RANK_METHODS', factor + '\n' + expectation)
                                      .replace('// RANK_DELTA', delta))
        (root / 'Oracle.csproj').write_text(
            '<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType>'
            '<TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>')
        subprocess.run([dotnet, 'build', '-c', 'Release', '--disable-build-servers', '-m:1'], cwd=root, check=True)
        result = subprocess.check_output([dotnet, 'bin/Release/net10.0/Oracle.dll'], cwd=root, text=True)
        fixture = CRATE / 'tests/fixtures/chess.txt'
        fixture.write_text(f'# ACEmulator/ACE {PIN}\n' + result, newline='\n')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source', type=Path, required=True)
    parser.add_argument('--dotnet', default='dotnet')
    args = parser.parse_args()
    generate(args.source, args.dotnet)

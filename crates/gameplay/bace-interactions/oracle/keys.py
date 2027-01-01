#!/usr/bin/env python3
"""Build pinned ACEmulator/ACE lock and charge methods against inert adapters."""
import argparse
import pathlib
import subprocess
import tempfile

PIN = "47edade3bd3f6044b676d4eb877c4965c7eda62b"
ROOT = pathlib.Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--source", required=True)
parser.add_argument("--dotnet", default="dotnet")
args = parser.parse_args()


def source(name):
    return subprocess.check_output(
        ["git", "-C", args.source, "show",
         f"{PIN}:Source/ACE.Server/WorldObjects/{name}.cs"], text=True
    )


def extract(src, start, end):
    i = src.index(start)
    return src[i:src.index(end, i)]


lock = source("Lock")
world = source("WorldObject")
# These exact methods receive an in-memory key, template and target. The
# original Key.HandleActionUseOnTarget guards and Door empty-code check are
# outside the extracted methods and covered separately in Rust.
program = """using System;
""" + extract(lock, "public enum UnlockResults", "public interface Lock") + """
enum PropertyBool { UnlimitedUse, Locked }
enum PropertyInt { Structure }
enum WeenieType { Key, Lockpick }
enum Sound { LockSuccess }
enum ChatMessageType { Broadcast }
class GameMessageSystemChat { public GameMessageSystemChat(params object[] fields) {} }
class GameMessageSound { public GameMessageSound(params object[] fields) {} }
class GameMessagePublicUpdatePropertyBool { public GameMessagePublicUpdatePropertyBool(params object[] fields) {} }
class GameMessagePublicUpdatePropertyInt { public GameMessagePublicUpdatePropertyInt(params object[] fields) {} }
class Player : WorldObject {
    public bool Consumed;
    public Player Session => this;
    public Player Network => this;
    public void EnqueueSend(object message) {}
    public void SendUseDoneEvent() {}
    public bool TryConsumeFromInventoryWithNetworking(WorldObject item, int amount) {
        Consumed = amount == 1;
        return Consumed;
    }
}
class DatabaseManager {
    public static DatabaseManager World = new();
    public static int? Max, Value;
    public DatabaseManager GetCachedWeenie(int id) => this;
    public int? GetValue() => Value;
    public int? GetMaxStructure() => Max;
}
class WorldObject {
    public bool IsOpen, IsLocked, Unlimited;
    public string Name = "fixture";
    public int Guid = 1, WeenieClassId = 1, Value;
    public ushort? Structure;
    public WeenieType WeenieType => WeenieType.Key;
    public bool? GetProperty(PropertyBool p) => Unlimited;
    public void EnqueueBroadcast(params object[] messages) {}
""" + extract(world, "public int StructureUnitValue", "\n    }") + """
}
class Key : WorldObject { public string KeyCode; public bool OpensAnyLock; }
class Chest : WorldObject { public string LockCode; }
class Door : WorldObject { public string LockCode; }
class Oracle {
    static Oracle log = new();
    void Warn(string message) => throw new Exception(message);
""" + extract(lock, "public static void ConsumeUnlocker", "public static uint GetEffectiveLockpickSkill") + """
""" + extract(lock, "public static string GetLockCode", "public static UnlockResults Unlock(WorldObject target, uint") + """
    static int? Number(string s) => s == "-" ? null : int.Parse(s);
    static string Code(string s) => s == "-" ? null : s;
    static void Main() {
        string line;
        while ((line = Console.ReadLine()) != null) {
            var c = line.Split('|');
            var player = new Player();
            WorldObject target = c[0] == "door" ? new Door { LockCode = Code(c[1]) }
                                                 : new Chest { LockCode = Code(c[1]) };
            target.IsOpen = c[2] == "1";
            target.IsLocked = c[3] == "1";
            var key = new Key { KeyCode = Code(c[4]), OpensAnyLock = c[5] == "1",
                Unlimited = c[6] == "1", Structure = (ushort?)Number(c[7]), Value = int.Parse(c[8]) };
            DatabaseManager.Value = Number(c[9]);
            DatabaseManager.Max = Number(c[10]);
            var result = Unlock(target, key);
            if (result == UnlockResults.UnlockSuccess) ConsumeUnlocker(player, key, target, true);
            Console.WriteLine($"{line}|{result}|{target.IsLocked}|{key.Structure}|{key.Value}|{player.Consumed}");
        }
    }
}
"""

rows = """door|prisonkey|0|1|PrisonKey|0|0|3|100|100|3
door|prisonkey|0|1|prisonkey|0|0|2|15|100|3
door|prisonkey|0|1|prisonkey|0|0|2|55|-90|3
door|prisonkey|0|1|prisonkey|0|0|2|33|5|-
door|prisonkey|0|1|prisonkey|0|0|2|33|-|3
door|prisonkey|0|1|wrong|0|0|3|100|100|3
door|prisonkey|1|1|wrong|0|0|3|100|100|3
door|prisonkey|0|0|wrong|0|0|3|100|100|3
door|prisonkey|0|0|prisonkey|0|0|3|100|100|3
chest|-|1|1|-|1|0|1|0|0|1
door|westarmorydoors|0|1|westarmorydoors|0|1|-|100|100|-
door|westarmorydoors|0|1|westarmorydoors|0|1|1|100|100|1
chest|grandcasinokey|0|1|grandcasinokey|0|0|25|0|0|25
chest|grandcasinokey|0|1|grandcasinokey|0|0|1|0|0|25
chest|exquisitekey|0|1|grandcasinokey|0|0|25|0|0|25
chest|exquisitekey|0|1|exquisitekey|0|0|25|0|0|25
chest|exquisitekey|0|1|-|1|0|1|0|0|1
chest|exquisitekey|0|1|_bohemund's_magic_key_|0|0|-|0|0|-
chest|exquisitekey|0|1|_BOHEMUND'S_MAGIC_KEY_|0|0|-|0|0|-
chest|exquisitekey|0|1|-|0|0|-|0|0|-
chest||0|1|-|1|0|1|1|1|1
"""
with tempfile.TemporaryDirectory(prefix="bace-keys-") as folder:
    folder = pathlib.Path(folder)
    version = subprocess.check_output([args.dotnet, "--version"], text=True).split(".")[0]
    (folder / "Oracle.csproj").write_text(
        '<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType>'
        f'<TargetFramework>net{int(version)}.0</TargetFramework></PropertyGroup></Project>'
    )
    (folder / "Program.cs").write_text(program)
    subprocess.run([args.dotnet, "build", "--nologo", "-o", "out"], cwd=folder, check=True)
    data = subprocess.check_output([args.dotnet, "out/Oracle.dll"], cwd=folder, input=rows, text=True)
    (ROOT / "tests/fixtures/ace_keys.txt").write_text(
        f"# ACE {PIN} LockHelper.Unlock + UnlockerHelper.ConsumeUnlocker\n"
        "# target|lock|open|locked|key|any|unlimited|uses|value|base|max|result|locked|uses|value|consumed\n"
        + data
    )

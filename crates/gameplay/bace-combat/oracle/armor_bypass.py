"""Compile pinned ACE armor modifiers, supplying synthetic skills and spell levels."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile

PIN = "47edade3bd3f6044b676d4eb877c4965c7eda62b"
PATH = "Source/ACE.Server/WorldObjects/WorldObject_Weapon.cs"


def method(source, signature):
    start = source.index(signature)
    depth = 0
    for end in range(source.index("{", start), len(source)):
        depth += (source[end] == "{") - (source[end] == "}")
        if not depth:
            return source[start:end + 1]
    raise ValueError(signature)


parser = argparse.ArgumentParser()
parser.add_argument("--source", required=True)
parser.add_argument("--dotnet", default="dotnet")
args = parser.parse_args()
original = subprocess.check_output(["git", "-C", args.source, "show", f"{PIN}:{PATH}"])
source = original.decode("utf-8-sig")
methods = "\n".join(method(source, signature) for signature in (
    "public static float GetArmorRendingMod(",
    "public static int GetBaseSkillImbued(",
    "public float GetArmorCleavingMod(WorldObject weapon)",
    "public float GetArmorCleavingMod()",
))
harness = """
using System;
public enum ImbuedSkillType { Melee, Missile, Magic }
public record CreatureSkill(ImbuedSkillType Kind, uint Base);
public class WorldObject {
    int level;
    WorldObject(int level) { this.level = level; }
    double? IgnoreArmor => level < 0 ? null : 1.0;
    int GetMaxSpellLevel() => level;
    static ImbuedSkillType GetImbuedSkillType(CreatureSkill s) => s.Kind;
    METHODS
    static void Main() {
        foreach (var kind in new[] { ImbuedSkillType.Melee, ImbuedSkillType.Missile })
            foreach (uint skill in new uint[] {0,124,125,144,145,160,161,250,300,359,360,399,400,401,550}) {
                var value = GetArmorRendingMod(new CreatureSkill(kind, skill));
                Console.WriteLine($"{kind},{skill},-1,{BitConverter.SingleToUInt32Bits(value)}");
            }
        for (int weapon = -1; weapon <= 8; weapon++)
            foreach (int actor in new[] {-1, 0, 6, 8}) {
                var value = new WorldObject(actor).GetArmorCleavingMod(new WorldObject(weapon));
                Console.WriteLine($"Cleave,{weapon},{actor},{BitConverter.SingleToUInt32Bits(value)}");
            }
    }
}
"""
with tempfile.TemporaryDirectory(prefix="bace-armor-") as directory:
    path = Path(directory)
    (path / "Oracle.csproj").write_text(
        '<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType>'
        '<TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>')
    (path / "Program.cs").write_text(harness.replace("METHODS", methods))
    subprocess.run([args.dotnet, "build", "--nologo", "-o", "out"], cwd=path, check=True)
    output = subprocess.check_output([args.dotnet, "out/Oracle.dll"], cwd=path, text=True)
fixture = Path(__file__).resolve().parents[1] / "tests/fixtures/armor_bypass.csv"
fixture.write_text(
    f"# ACEmulator/ACE {PIN} AGPL-3.0-only, synthetic inputs\n"
    f"# sha256 {hashlib.sha256(original).hexdigest()} {PATH}\n"
    "# kind,skill-or-weapon-level,actor-level,retained-f32-bits\n" + output)

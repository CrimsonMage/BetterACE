#!/usr/bin/env python3
"""Compile the pinned ACE GetManaCost and SkillCheck with controlled draws."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile

PIN = "47edade3bd3f6044b676d4eb877c4965c7eda62b"
args = argparse.ArgumentParser()
args.add_argument("--source", required=True)
opt = args.parse_args()
header = [f"# ACE {PIN} AGPL-3.0-only ACE contributors"]

def fetch(name):
    path = f"Source/ACE.Server/WorldObjects/{name}.cs"
    data = subprocess.check_output(["git", "-C", opt.source, "show", f"{PIN}:{path}"])
    header.append(f"# sha256 {hashlib.sha256(data).hexdigest()} {path}")
    return data.decode("utf-8-sig")

text = fetch("Creature_Magic")
start = text.index("public static uint GetManaCost(")
end = text.index("\n        }", start)
source = """
using System;
using ACE.Server.WorldObjects;
class ThreadSafeRandom {
    public static float[] draws;
    public static int used;
    public static float Next(float a, float b) => draws[used++];
}
class Program {
    // METHOD
    static void Main() {
        System.Globalization.CultureInfo.CurrentCulture = System.Globalization.CultureInfo.InvariantCulture;
        foreach (uint diff in new uint[]{25, 150, 375})
        foreach (uint cost in new uint[]{0, 7, 55})
        foreach (uint skill in new uint[]{0, 50, 150, 400})
        foreach (var draws in new float[][]{new[]{0f,0.9f,0f},new[]{0.5f,0.125f,0.5f},new[]{0.9f,0.25f,0.1f},new[]{0.1f,0.9f,0.95f}}) {
            ThreadSafeRandom.draws=draws;
            ThreadSafeRandom.used=0;
            uint result=GetManaCost(diff,cost,skill);
            Console.WriteLine($"{diff},{cost},{skill},{draws[0]:R},{draws[1]:R},{draws[2]:R},{result},{ThreadSafeRandom.used}");
        }
    }
}
""".replace("// METHOD",text[start:end+10])
with tempfile.TemporaryDirectory(prefix="bace-mana-") as temp:
    root = Path(temp)
    (root / "Mana.csproj").write_text('<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net8.0</TargetFramework><RollForward>Major</RollForward></PropertyGroup></Project>')
    (root / "Program.cs").write_text(source)
    (root / "SkillCheck.cs").write_text(fetch("SkillCheck"))
    subprocess.run(["dotnet","build","--nologo","-o","out"],cwd=root,check=True)
    output = subprocess.check_output(["dotnet","out/Mana.dll"],cwd=root,text=True)
(Path(__file__).parent.parent/"tests/fixtures/mana.csv").write_text("\n".join(header)+"\n"+output)

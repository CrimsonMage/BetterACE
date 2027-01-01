"""Run the CP04 vs SQLite lifecycle test without including build time."""

import argparse
import csv
from pathlib import Path
import subprocess
import sys
import tempfile
from statistics import median

from compare import ROOT, build, rust_env

CASE = "owned_saves::comparison::database::compare_player_database"


def measure(executable, directory, pressure):
    command = [executable, CASE, "--exact", "--ignored", "--nocapture"]
    if pressure:
        command = [
            sys.executable,
            str(ROOT / "docs/journal-probe/pressure.py"),
            str(directory),
            *command,
        ]
    env = rust_env()
    env["BACE_JOURNAL_DISK"] = str(directory)
    result = subprocess.run(command, env=env, stdout=subprocess.PIPE, text=True)
    print(result.stdout, end="")
    result.check_returncode()
    rows = []
    for line in result.stdout.splitlines():
        if line.startswith("v4 "):
            row = dict(field.split("=", 1) for field in line.split()[1:])
            rows.append({"disk": "pressure" if pressure else "ambient", **row})
    expected = {(str(i), engine) for i in range(1, 5) for engine in ("journal-v4", "sqlite")}
    if len(rows) != 8 or {(r["run"], r["backend"]) for r in rows} != expected:
        raise RuntimeError("Missing or duplicate benchmark result")
    print("Median of four samples in ms, including per-run percentiles")
    print(f"{'metric':<18} {'journal-v4':>12} {'sqlite':>12}")
    for key in rows[0]:
        if key.endswith("_ns"):
            values = [
                median(int(r[key]) for r in rows if r["backend"] == engine) / 1e6
                for engine in ("journal-v4", "sqlite")
            ]
            print(f"{key[:-3]:<18} {values[0]:12.4f} {values[1]:12.4f}")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--disk", type=Path, default=Path.cwd(), help="existing scratch directory")
    parser.add_argument("--csv", type=Path, help="new file for raw paired timings")
    parser.add_argument("--pressure", action="store_true", help="also run four competing fsync writers")
    args = parser.parse_args()
    if not args.disk.is_dir() or (args.csv and args.csv.exists()):
        parser.error("Use an existing directory and a new CSV path")
    executable = build()
    with tempfile.TemporaryDirectory(dir=args.disk.resolve()) as scratch:
        rows = measure(executable, scratch, False)
        if args.pressure:
            rows.extend(measure(executable, scratch, True))
    if args.csv:
        with args.csv.open("x", newline="", encoding="utf-8") as stream:
            writer = csv.DictWriter(stream, list(rows[0]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)


if __name__ == "__main__":
    main()

"""Run the live player-store comparison and reject incomplete result sets."""

import argparse
import csv
import os
from pathlib import Path
import statistics
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[4]
FIELDS = "backend,round,phase,count,sum_ns,p50_ns,p95_ns,p99_ns,max_ns".split(",")
PHASES = {
    "open": 1,
    "ready_including_open": 1,
    "read": 500,
    "reread": 500,
    "account_roster": 500,
    "enter": 500,
    "save": 500,
    "read_500_concurrent_16": 1,
}


def summarize(lines):
    rows = {}
    for row in csv.DictReader(lines, fieldnames=FIELDS):
        if row["backend"] not in {"journal", "sqlite"}:
            continue
        key = row["backend"], int(row["round"]), row["phase"]
        count, total, p50, p95, p99, worst = (int(row[f]) for f in FIELDS[3:])
        if (key in rows or count != PHASES[row["phase"]]
                or not 0 < p50 <= p95 <= p99 <= worst <= total <= count * worst):
            raise ValueError(f"Invalid measurement {key}")
        rows[key] = row
    expected = {(name, run, phase) for name in ("journal", "sqlite")
                for run in range(4) for phase in PHASES}
    if set(rows) != expected:
        raise ValueError(f"Incomplete comparison, missing {expected - set(rows)}")
    print("Median of four measured phase totals in milliseconds")
    print(f"{'Phase':28} {'Journal':>12} {'SQLite':>12}")
    for phase in PHASES:
        values = [statistics.median(int(rows[name, i, phase]["sum_ns"])
                                    for i in range(4)) / 1e6
                  for name in ("journal", "sqlite")]
        print(f"{phase:28} {values[0]:12.2f} {values[1]:12.2f}")
    return rows.values()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--disk", type=Path, default=Path.cwd(),
                        help="Existing scratch directory on the device to test")
    parser.add_argument("--csv", type=Path, help="New output file for every round")
    parser.add_argument("--report", type=Path, help="Summarize a saved CSV without running Cargo")
    args = parser.parse_args()
    if args.csv and args.csv.exists():
        parser.error("Choose a new CSV filename")
    if args.report:
        lines = args.report.read_text(encoding="utf-8").splitlines()
    else:
        command = ["cargo", "test", "--release", "-p", "bace-db-sqlite", "--lib",
                   "compare_populated", "--", "--ignored", "--nocapture"]
        env = dict(os.environ, BACE_JOURNAL_DISK=str(args.disk.resolve(strict=True)))
        proc = subprocess.run(command, cwd=ROOT, env=env, stdout=subprocess.PIPE,
                              text=True, check=False)
        if proc.returncode:
            sys.stderr.write(proc.stdout)
            raise SystemExit(proc.returncode)
        lines = proc.stdout.splitlines()
    results = summarize(lines)
    if args.csv:
        with args.csv.open("x", encoding="utf-8", newline="") as out:
            writer = csv.DictWriter(out, fieldnames=FIELDS, lineterminator="\n")
            writer.writeheader()
            writer.writerows(results)


if __name__ == "__main__":
    main()

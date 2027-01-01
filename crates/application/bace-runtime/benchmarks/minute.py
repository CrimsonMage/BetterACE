#!/usr/bin/env python3
"""Measure a standalone Linux game process during the UDP driver's timed minute."""

import argparse
import csv
import os
from pathlib import Path
from statistics import mean
import sys
import threading
import time


def counters(path):
    values = {}
    for line in path.read_text().splitlines():
        key, _, value = line.partition(":")
        parts = value.split()
        if parts and parts[0].isdigit():
            values[key] = int(parts[0])
    return values


def sample(proc, started, identity, hz):
    elapsed = time.monotonic() - started
    # The executable name in parentheses may contain spaces.
    stat = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    if stat[19] != identity:
        raise ValueError("server process changed")
    status = counters(proc / "status")
    io = counters(proc / "io")
    return dict(seconds=round(elapsed, 6), ticks=int(stat[11]) + int(stat[12]),
                hz=hz, rss_kib=status["VmRSS"], swap_kib=status["VmSwap"],
                threads=status["Threads"], disk_read=io["read_bytes"],
                disk_write=io["write_bytes"])


def measure(pid, stream):
    proc = Path("/proc") / str(pid)
    identity = (proc / "stat").read_text().rsplit(")", 1)[1].split()[19]
    hz = os.sysconf("SC_CLK_TCK")
    rows = []
    stop = threading.Event()
    errors = []

    def poll(started):
        try:
            for index in range(300):
                if stop.wait(max(0, started + index / 5 - time.monotonic())):
                    break
                rows.append(sample(proc, started, identity, hz))
        except (OSError, KeyError, ValueError) as error:
            errors.append(error)

    worker = None
    passed = False
    minute = False
    started_at = None
    try:
        for line in stream:
            if "comparison inventory world_start " in line:
                if worker:
                    raise ValueError("multiple measurement windows")
                started_at = time.monotonic()
                worker = threading.Thread(target=poll, args=(started_at,))
                worker.start()
            elif "comparison inventory workload_end " in line:
                if started_at is None or stop.is_set() or time.monotonic() - started_at < 59.9:
                    raise ValueError("invalid measurement window")
                stop.set()
            elif "comparison minute_result " in line:
                minute = True
            elif "test result:" in line:
                passed = minute and stop.is_set() and "test result: ok. 1 passed;" in line
            print(line, end="", file=sys.stderr)
    finally:
        stop.set()
        if worker:
            worker.join()
    if errors:
        raise errors[0]
    if not passed:
        raise ValueError("a complete passing single-test driver log is required")
    return rows


def report(rows):
    if len(rows) < 275 or not 0 <= rows[0]["seconds"] < .5 or not 59.5 < rows[-1]["seconds"] <= 60:
        raise ValueError("incomplete minute")
    hz = rows[0]["hz"]
    if hz <= 0:
        raise ValueError("invalid clock frequency")
    for a, b in zip(rows, rows[1:]):
        if not 0 < b["seconds"] - a["seconds"] < .5 or b["hz"] != hz:
            raise ValueError("irregular sample interval or clock frequency")
        if any(b[k] < a[k] for k in ("ticks", "disk_read", "disk_write")):
            raise ValueError("counter reset")

    def cores(a, b):
        return (b["ticks"] - a["ticks"]) / hz / (b["seconds"] - a["seconds"])

    first, last = rows[0], rows[-1]
    cpu = [cores(a, b) for a, b in zip(rows, rows[5:])]
    rss = [r["rss_kib"] / 1024 for r in rows]
    print(f"{len(rows)} samples over {last['seconds'] - first['seconds']:.3f} s")
    print(f"RSS MiB min/mean/max {min(rss):.2f} / {mean(rss):.2f} / {max(rss):.2f}")
    print(f"Peak swap MiB {max(r['swap_kib'] for r in rows) / 1024:.2f}")
    print(f"Mean CPU cores {cores(first, last):.3f}, rolling ~1 s range {min(cpu):.3f}–{max(cpu):.3f}")
    for key in ("disk_read", "disk_write"):
        print(f"{key} MiB {(last[key] - first[key]) / 2**20:.2f}")
    # The published CSV includes an independent journal audit. Resource
    # sampling alone cannot infer player saves from process write counts.
    for key in ("transactions", "player_writes", "journal_bytes"):
        if key in first:
            if any(b[key] < a[key] for a, b in zip(rows, rows[1:])):
                raise ValueError(f"{key} counter reset")
            print(f"{key} {last[key] - first[key]:.0f}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path)
    parser.add_argument("--pid", type=int, help="sample this server while reading live driver output from stdin")
    args = parser.parse_args()
    if args.pid is None:
        with args.csv.open() as source:
            report([{k: float(v) for k, v in row.items() if v} for row in csv.DictReader(source)])
    else:
        rows = measure(args.pid, sys.stdin)
        report(rows)
        with args.csv.open("x") as output:
            writer = csv.DictWriter(output, fieldnames=rows[0], lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)

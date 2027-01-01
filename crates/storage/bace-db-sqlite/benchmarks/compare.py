"""Compare BetterACE's rolling journal to a local or user-selected database."""

import argparse
import csv
import importlib.util
import json
import os
import subprocess
import tempfile
from contextlib import closing
from pathlib import Path
from statistics import median

from adapters import Store
from workload import fixture, measure

ROOT = Path(__file__).resolve().parents[4]
TEST = "owned_saves::comparison::measurements::compare_journal"
ENGINES = ("sqlite", "sqlite-dbapi", "postgres", "mysql", "mariadb")


def rust_env():
    return {k: v for k, v in os.environ.items() if not k.startswith("BACE_BENCH_")}


def build():
    result = subprocess.run(
        [
            "cargo",
            "test",
            "--release",
            "-p",
            "bace-db-sqlite",
            "--lib",
            "--no-run",
            "--message-format=json-render-diagnostics",
        ],
        cwd=ROOT,
        env=rust_env(),
        stdout=subprocess.PIPE,
        check=True,
    )
    for line in result.stdout.splitlines():
        event = json.loads(line)
        if (
            event["reason"] == "compiler-artifact"
            and event["target"]["name"] == "bace_db_sqlite"
            and event.get("executable")
        ):
            return event["executable"]
    raise RuntimeError("Missing Rust comparison test executable")


def rust(executable, path, backend, args):
    env = rust_env()
    env.update(
        BACE_JOURNAL_PROFILE=args.profile,
        BACE_JOURNAL_RUNS="1",
        BACE_JOURNAL_DISK=str(path),
        BACE_PORTABLE_CASE=f"{backend} {args.owners} {args.waves} {args.group}",
    )
    result = subprocess.run(
        [executable, "--exact", TEST, "--ignored", "--nocapture"],
        env=env,
        stdout=subprocess.PIPE,
        text=True,
        check=True,
    )
    if backend == "export":
        return
    (report,) = [
        line for line in result.stdout.splitlines() if line.startswith("metrics ")
    ]
    return dict(pair.split("=", 1) for pair in report.split()[1:])


def load_adapter(path):
    spec = importlib.util.spec_from_file_location("custom_store", path)
    if spec is None:
        raise ValueError("Supply a trusted Python adapter file")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.create


def run(args, root):
    executable = build()
    backend = args.backend
    if args.adapter:
        create = load_adapter(args.adapter)
        backend = "custom-" + args.adapter.stem
    else:

        def create(path):
            return Store(backend, path)

    if backend != "sqlite":
        print(
            "Adapter timing includes driver and round trips. Only grouped version checks "
            "and snapshot reads are required. Reconnect leaves the database service running."
        )
        rust(executable, root, "export", args)
        with (root / "fixture.bin").open("rb") as stream:
            data = fixture(stream, args.owners, args.waves, args.group)
    if args.reads == "warm-only":
        print("Warm sweep only. Mixed and behind read columns are unused (zero).")
    rows = []
    pair = ["journal-v3", backend]
    for i in range(args.runs):
        for engine in pair:
            print(f"Pair {i + 1}/{args.runs}   {engine}", flush=True)
            if engine in ("journal-v3", "sqlite"):
                row = rust(
                    executable,
                    root,
                    "players" if engine == "journal-v3" else engine,
                    args,
                )
            else:
                with (
                    tempfile.TemporaryDirectory(dir=root) as temp,
                    closing(create(Path(temp))) as db,
                ):
                    row = measure(db, data)
            row.update(
                run=i + 1,
                backend=engine,
                owners=args.owners,
                waves=args.waves,
                group=args.group,
                profile=args.profile,
            )
            rows.append(row)
        pair.reverse()
    return rows


def report(rows):
    print("Medians of verified runs. Latencies in microseconds.")
    fields = ("rate", "p99_us", "service99_us", "mixed99_us", "read99_us")
    print(
        f"{'backend':<18} {'saves/s':>11} {'ack99':>11} {'service99':>11} "
        f"{'mixed99':>11} {'warm99':>11}"
    )
    medians = {}
    for engine in dict.fromkeys(row["backend"] for row in rows):
        values = [
            median(float(r[k]) for r in rows if r["backend"] == engine) for k in fields
        ]
        print(f"{engine:<18}", *(f"{v:11.1f}" for v in values))
        medians[engine] = dict(zip(fields, values))
    for engine in medians:
        sample = [r for r in rows if r["backend"] == engine]
        if sample[0].get("reconnect_us") not in (None, ""):
            value = median(float(r["reconnect_us"]) for r in sample)
            print(f"{engine} client reconnect + first tree read   {value:.1f} us")
        else:
            value = median(float(r["reopen_us"]) for r in sample)
            print(f"{engine} process reopen + first player lookup   {value:.1f} us")
    journal, other = medians.values()
    ratios = []
    for key, label in (
        ("rate", "saves/s"),
        ("p99_us", "ack99"),
        ("read99_us", "warm99"),
    ):
        # Integer microsecond timing can round a short operation to zero.
        if other[key] and journal[key]:
            ratio = journal[key] / other[key]
            value = f"{ratio:.2f}x" if ratio >= 0.01 else f"{ratio:.3g}x"
        else:
            value = "n/a"
        ratios.append(f"{label} {value}")
    print("Journal / comparison medians   " + "   ".join(ratios))
    print("Higher saves/s and lower latencies are better.")


def parse(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    choice = parser.add_mutually_exclusive_group()
    choice.add_argument("--backend", choices=ENGINES, default="sqlite")
    choice.add_argument(
        "--adapter",
        type=Path,
        help="trusted local Python file exporting create(directory)",
    )
    parser.add_argument(
        "--disk", type=Path, default=Path.cwd(), help="existing scratch directory"
    )
    parser.add_argument("--csv", type=Path, help="new results file")
    for key, default in (("owners", 250), ("waves", 8), ("group", 16), ("runs", 3)):
        parser.add_argument(
            "--" + key, type=int, default=default, help=f"default {default}"
        )
    parser.add_argument(
        "--reads",
        choices=("after", "concurrent", "warm-only"),
        default="after",
        help="When to read inventory relative to commits (Rust backends only for non-default choices)",
    )
    args = parser.parse_args(argv)
    if args.reads != "after" and (args.backend != "sqlite" or args.adapter):
        parser.error("Alternate read schedules require the Rust SQLite comparison")
    args.profile = {
        "after": "portable",
        "concurrent": "portable-concurrent",
        "warm-only": "portable-writes",
    }[args.reads]
    if not (
        1 <= args.owners <= 10000
        and 1 <= args.waves <= 128
        and args.owners * args.waves <= 10000
        and 1 <= args.group <= 64
        and 1 <= args.runs <= 20
    ):
        parser.error("require 1..10000 saves, 1..128 waves, group 1..64 and runs 1..20")
    if args.csv and args.csv.exists():
        parser.error("CSV already exists")
    return args


def write_csv(path, rows):
    with path.open("x", newline="", encoding="utf-8") as out:
        fields = list(dict.fromkeys(k for row in rows for k in row))
        writer = csv.DictWriter(out, fieldnames=fields, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def main():
    args = parse()
    with tempfile.TemporaryDirectory(dir=args.disk.resolve()) as temp:
        rows = run(args, Path(temp))
    if args.csv:
        write_csv(args.csv, rows)
    report(rows)


if __name__ == "__main__":
    main()

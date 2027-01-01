#!/usr/bin/env python3
"""Run one BetterACE build or disposable benchmark in a Linux user scope."""

import argparse
import os
from pathlib import Path
import sys


UNIT = "bace-benchmark.scope"
GIB = 1024 ** 3


def preflight(scope, budget):
    mem = {}
    for line in Path("/proc/meminfo").read_text().splitlines():
        key, _, value = line.partition(":")
        if key in ("MemAvailable", "SwapFree"):
            mem[key] = int(value.split()[0]) * 1024
    available = mem["MemAvailable"]
    # A smaller ancestor cgroup may run out of space before the host.
    for parent in scope.parents:
        if parent == Path("/sys/fs/cgroup"):
            break
        limit = (parent / "memory.max").read_text().strip()
        if limit != "max":
            available = min(available, int(limit) - int((parent / "memory.current").read_text()))
    pressure = {}
    for resource in ("memory", "io", "cpu"):
        line = Path("/proc/pressure", resource).read_text().splitlines()[0]
        pressure[resource] = float(dict(field.split("=") for field in line.split()[1:])["avg10"])
    print(
        f"BetterACE guard | available {available / GIB:.2f} GiB | "
        f"free swap {mem['SwapFree'] / GIB:.2f} GiB | stalls over 10 s {pressure} (%)",
        file=sys.stderr,
    )
    check_headroom(available, mem["SwapFree"], budget, pressure)


def check_headroom(available, swap_free, budget, pressure):
    required = budget + (6 if swap_free < 2 * GIB else 4) * GIB
    if available < required:
        raise RuntimeError(f"need {required // GIB} GiB available before launch")
    for resource, maximum in (("memory", 2), ("io", 15), ("cpu", 75)):
        if pressure[resource] >= maximum:
            raise RuntimeError(f"{resource} stall time reached {maximum}% or more")


def verify_scope(scope, budget, percent):
    if scope.name != UNIT:
        raise RuntimeError("missing benchmark scope")
    quota, period = (scope / "cpu.max").read_text().split()
    if (
        quota == "max"
        or int(quota) * 100 > percent * int(period)
        or (scope / "memory.high").read_text().strip() != str(budget)
        or (scope / "memory.swap.max").read_text().strip() != "0"
    ):
        raise RuntimeError("missing CPU, memory or swap controls")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--memory-gib", type=int, default=6, help="soft RAM threshold (default 6)")
    parser.add_argument("--check", action="store_true", help="only check controls and headroom")
    parser.add_argument("--entered", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command
    if command[:1] == ["--"]:
        command = command[1:]
    if args.memory_gib < 1 or bool(command) == args.check:
        parser.error("use a positive RAM threshold and either --check or -- COMMAND [ARGS...]")
    if sys.platform != "linux":
        parser.error("requires Linux with systemd user scopes and cgroup v2")
    percent = max(50, min(800, (len(os.sched_getaffinity(0)) - 2) * 100))
    if not args.entered:
        # A fixed unit name excludes a second launch while any child remains.
        os.execvp("systemd-run", [
            "systemd-run", "--user", "--scope", "--quiet", "--collect",
            "--expand-environment=no", f"--unit={UNIT}", "--description=BetterACE benchmark",
            f"--property=CPUQuota={percent}%", f"--property=MemoryHigh={args.memory_gib}G",
            "--property=MemorySwapMax=0", "--", sys.executable, str(Path(__file__).resolve()),
            "--entered", *sys.argv[1:],
        ])
    group = Path("/proc/self/cgroup").read_text().strip().removeprefix("0::/")
    scope = Path("/sys/fs/cgroup") / group
    budget = args.memory_gib * GIB
    verify_scope(scope, budget, percent)
    preflight(scope, budget)
    print(f"BetterACE guard | CPU {percent}% | memory.high {args.memory_gib} GiB | swap 0",
          file=sys.stderr)
    if not args.check:
        os.environ.setdefault("CARGO_BUILD_JOBS", "2")
        os.environ.setdefault("RUST_TEST_THREADS", "2")
        os.execvp(command[0], command)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, IndexError, KeyError, RuntimeError) as error:
        sys.exit(f"BetterACE guard could not launch the command ({error})")

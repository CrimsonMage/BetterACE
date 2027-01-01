"""Time durable player saves in groups on a populated shard or SQL service."""
import argparse
import csv
import subprocess
import tempfile
from contextlib import closing
from pathlib import Path
from statistics import median
from time import perf_counter_ns as clock

from adapters import Store
from compare import build, rust_env
from workload import percentile, row

TEST = "owned_saves::comparison::scale::groups::grouped_shard"
FIELDS = "backend round width saves commits elapsed_ns p50_ns p99_ns max_ns".split()
WIDTHS = (1, 4, 8, 16)
FIRST = 0x50000001
SAMPLE = 500
ROUNDS = 4


def fixture(stream):
    if stream.read(8) != b"BACEGRP1":
        raise ValueError("Unknown grouped shard")
    seeds = []
    item = 0x80000000
    for i in range(30000):
        owner = FIRST + i
        player = row(stream)
        if player[:2] != (owner, 2):
            raise ValueError("Invalid player seed")
        seeds.append((owner, *player))
        for _ in range(i % 13):
            child = row(stream)
            if child[:2] != (item, 1):
                raise ValueError("Invalid item seed")
            seeds.append((owner, *child))
            item += 1
    waves = []
    for wave in range(ROUNDS * len(WIDTHS)):
        updates = [row(stream) for _ in range(SAMPLE)]
        ids = [r[0] for r in updates]
        if (len(set(ids)) != SAMPLE or min(ids) < FIRST or max(ids) >= FIRST + 30000
                or any(r[1] != wave + 2 for r in updates)
                or (waves and ids != [r[0] for r in waves[0]])):
            raise ValueError("Invalid update schedule")
        waves.append(updates)
    if stream.read(1):
        raise ValueError("Trailing fixture data")
    return seeds, waves


class GroupStore(Store):
    """Send one set-based CAS statement per group, including the tail."""
    def statement(self, n):
        if n == 1:
            return (f"UPDATE {self.table} SET revision=revision+1,payload=%s "
                    "WHERE object_id=%s AND revision=%s")
        if self.engine == "postgres":
            values = ",".join(["(%s::bytea,%s::bigint,%s::bigint)"] * n)
            return (f"UPDATE {self.table} AS t SET revision=t.revision+1,payload=v.data "
                    f"FROM (VALUES {values}) AS v(data,id,rev) "
                    "WHERE t.object_id=v.id AND t.revision=v.rev")
        rows = " UNION ALL ".join(["SELECT CAST(%s AS BINARY) AS data,%s AS id,%s AS rev"] * n)
        return (f"UPDATE {self.table} AS t JOIN ({rows}) AS v "
                "ON t.object_id=v.id AND t.revision=v.rev "
                "SET t.revision=t.revision+1,t.payload=v.data")

    def save(self, changes):
        args = [arg for key, version, data in changes for arg in (data, key, version)]
        with closing(self.db.cursor()) as c:
            c.execute(self.begin)
            try:
                c.execute(self.statement(len(changes)), args)
                if c.rowcount != len(changes):
                    c.execute("ROLLBACK")
                    return False
                c.execute("COMMIT")
                return True
            except BaseException:
                c.execute("ROLLBACK")
                raise

    def verify(self, changes):
        with closing(self.db.cursor()) as c:
            for key, version, payload in changes:
                c.execute(f"SELECT revision,payload FROM {self.table} WHERE object_id=%s", (key,))
                if c.fetchone() != (version + 1, payload):
                    raise ValueError(f"Wrong persisted player {key}")


class PairedJournal:
    """Record CP05 timings and rendezvous outside each measured wave."""

    def __init__(self, child):
        self.child = child
        self.results = []

    def next_turn(self):
        for line in self.child.stdout:
            if line.startswith("groups,cp05,"):
                self.results.append(line.strip().split(",")[1:])
            elif line.startswith("tail,"):
                print(line.strip())
            elif line.startswith("turn,"):
                return line.strip()
        return None

    def wait(self, run, width):
        if self.next_turn() != f"turn,{run},{width}":
            raise ValueError("SQL and CP05 wave order disagree")

    def resume(self, run, width):
        print(f"turn,{run},{width}", file=self.child.stdin, flush=True)

    def finish(self):
        if self.next_turn() is not None:
            raise ValueError("Unexpected extra wave")
        if self.child.wait():
            raise RuntimeError("Journal verification failed")
        return self.results


def measure(store, seeds, waves, journal=None):
    store.seed(seeds)
    # Deliberately stale final row. Verify the first update also rolled back.
    first, (key, rev, data) = waves[0][:2]
    if store.save([first, (key, rev + 1, data)]):
        raise ValueError("Stale group accepted")
    store.verify([(k, v - 1, b) for _, k, v, b in seeds if k in (first[0], key)])
    results = []
    if journal:
        journal.wait(0, 0)
        journal.resume(0, 0)
    for i, changes in enumerate(waves):
        run, step = divmod(i, len(WIDTHS))
        width = WIDTHS[(run + step) % len(WIDTHS)]
        if journal:
            journal.wait(run, width)
        samples = []
        start = clock()
        for offset in range(0, len(changes), width):
            begin = clock()
            if not store.save(changes[offset:offset + width]):
                raise ValueError("Valid group rejected")
            samples.append(clock() - begin)
        elapsed = clock() - start
        results.append([store.engine, run, width, len(changes), len(samples), elapsed,
                        percentile(samples, 50), percentile(samples, 99), max(samples)])
        store.verify(changes)
        if journal:
            journal.resume(run, width)
    if journal:
        results.extend(journal.finish())
    store.reopen()
    store.verify(waves[-1])
    return results


def run(directory, backend):
    env = rust_env()
    env.pop("BACE_GROUP_EXPORT", None)
    env.pop("BACE_GROUP_SERVICE", None)
    env["BACE_JOURNAL_DISK"] = str(directory)
    if backend != "embedded":
        env["BACE_GROUP_EXPORT"] = "1"
    command = [build(), "--exact", TEST, "--ignored", "--nocapture"]
    proc = subprocess.run(command,
                          stdout=subprocess.PIPE, env=env, text=True, check=True)
    if backend == "embedded":
        for line in proc.stdout.splitlines():
            if line.startswith("tail,"):
                print(line)
        return [line.split(",")[1:] for line in proc.stdout.splitlines()
                if line.startswith("groups,")]
    with (directory / "groups.bin").open("rb") as f:
        seeds, waves = fixture(f)
    with closing(GroupStore(backend, directory)) as store:
        with closing(store.db.cursor()) as c:
            c.execute("SELECT version()")
            version = c.fetchone()[0]
            print(version)
            if backend != "postgres":
                if ("mariadb" in version.lower()) != (backend == "mariadb"):
                    raise ValueError("Wrong SQL engine")
                c.execute("SELECT @@log_bin,@@sync_binlog")
                binary_log, sync = c.fetchone()
                if binary_log and sync != 1:
                    raise ValueError("Require sync_binlog=1 when logging")
        del env["BACE_GROUP_EXPORT"]
        env["BACE_GROUP_SERVICE"] = "1"
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              text=True, env=env) as child:
            return measure(store, seeds, waves, PairedJournal(child))


def summarize(results, engines):
    times = {}
    for engine, *values in results:
        run, width, saves, commits, elapsed, p50, p99, peak = map(int, values)
        key = engine, run, width
        if (key in times or width not in WIDTHS or saves != SAMPLE
                or commits != (saves + width - 1) // width
                or not 0 < p50 <= p99 <= peak <= elapsed):
            raise ValueError(f"Invalid grouped measurement {key}")
        times[key] = elapsed
    if set(times) != {(e, r, w) for e in engines for r in range(ROUNDS) for w in WIDTHS}:
        raise ValueError("Incomplete group comparison")
    print("Median milliseconds for 500 saves")
    print("engine             1          4          8         16")
    for engine in engines:
        print(f"{engine:10}", *(f"{median(times[engine, r, w] for r in range(ROUNDS))/1e6:10.2f}"
                               for w in WIDTHS))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", choices=("embedded", "postgres", "mariadb", "mysql"),
                        default="embedded")
    parser.add_argument("--disk", type=Path, default=Path.cwd())
    parser.add_argument("--csv", type=Path)
    args = parser.parse_args()
    if args.csv and args.csv.exists():
        parser.error("Choose a new CSV filename")
    with tempfile.TemporaryDirectory(dir=args.disk.resolve(strict=True)) as directory:
        results = run(Path(directory), args.backend)
    summarize(results, ["cp05", "sqlite"] if args.backend == "embedded" else ["cp05", args.backend])
    if args.csv:
        with args.csv.open("x", newline="", encoding="utf-8") as out:
            writer = csv.writer(out, lineterminator="\n")
            writer.writerow(FIELDS)
            writer.writerows(results)


if __name__ == "__main__":
    main()

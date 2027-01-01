"""Read the private BACEFIX1 fixture emitted by the Rust test executable."""

import hashlib
import struct
from time import perf_counter_ns as clock

ROW = struct.Struct("<IqI")
MAX_BYTES = (2 << 20) + 52


def inspect(data):
    if not 52 <= len(data) <= MAX_BYTES:
        raise ValueError("Invalid envelope size")
    magic, version, _, _, flags, size = struct.unpack_from("<8sHHHHI", data)
    if (magic, version, flags, size) != (b"ACERBIN\0", 1, 0, len(data) - 52):
        raise ValueError("Invalid envelope header")
    if hashlib.sha256(data[:20] + data[52:]).digest() != data[20:52]:
        raise ValueError("Payload checksum mismatch")


def row(stream):
    key, version, size = ROW.unpack(stream.read(ROW.size))
    if size > MAX_BYTES:
        raise ValueError("Oversized fixture")
    data = stream.read(size)
    if len(data) != size:
        raise ValueError("Truncated fixture")
    inspect(data)
    return key, version, data


def fixture(stream, owners, waves, group):
    if stream.read(8) != b"BACEFIX1":
        raise ValueError("Unknown fixture format")
    seeds = []
    trees = {}
    for _ in range(owners):
        tree = tuple(row(stream) for _ in range(3))
        owner = tree[0][0]
        if owner in trees or [r[:2] for r in tree] != [
            (owner + i, 1) for i in range(3)
        ]:
            raise ValueError("Unexpected seed rows")
        trees[owner] = tree
        seeds.extend((owner, *r) for r in tree)
    schedule = []
    for _ in range(waves):
        batches = []
        for i, (owner, tree) in enumerate(trees.items()):
            expected = [owner, owner + 2] if i % 4 == 0 else [owner]
            if stream.read(1) != bytes([len(expected)]):
                raise ValueError("Missing or invalid batch")
            batch = tuple(row(stream) for _ in expected)
            updated = list(tree)
            for key, (actual, version, data) in zip(expected, batch):
                if actual != key or tree[key - owner][1] != version:
                    raise ValueError("Unexpected update or stale version")
                updated[key - owner] = (key, version + 1, data)
            batches.append(batch)
            trees[owner] = tuple(updated)
        schedule.append(
            [
                (tuple(batches[i : i + group]), trees[batches[i][0][0]])
                for i in range(0, owners, group)
            ]
        )
    if stream.read(1):
        raise ValueError("Trailing fixture data")
    return tuple(seeds), schedule, list(trees.values())


def probe(store, expected):
    begin = clock()
    rows = tuple(store.read(expected[0][0]))
    for _, _, data in rows:
        inspect(data)
    elapsed = (clock() - begin) // 1000
    if rows != expected:
        raise ValueError(f"Wrong owner snapshot for {expected[0][0]}")
    return elapsed


def percentile(samples, p):
    return sorted(samples)[(p * len(samples) - 1) // 100]


def measure(store, workload):
    seeds, schedule, final = workload
    store.seed(seeds)
    # The second update is stale. The first must roll back with it.
    actor, (key, version, data) = schedule[0][0][0][0]
    if store.commit(((actor, (key, version + 1, data)),)) is not False:
        raise ValueError("Adapter accepted stale batch")
    probe(store, tuple(r[1:] for r in seeds[:3]))

    latency, service, wait, mixed, behind = [], [], [], [], []
    start = clock()
    for wave in schedule:
        queued = clock()
        for group, tree in wave:
            begin = clock()
            if store.commit(group) is not True:
                raise ValueError("Valid commit failed")
            done = clock()
            mixed.append(probe(store, tree))
            behind.append((clock() - begin) // 1000)
            latency.extend([(done - queued) // 1000] * len(group))
            service.extend([(done - begin) // 1000] * len(group))
            wait.extend([(begin - queued) // 1000] * len(group))
    elapsed = clock() - start
    stride = 73 if len(final) % 73 else 1
    reads = [probe(store, final[i * stride % len(final)]) for i in range(len(final))]
    begin = clock()
    store.reopen()
    probe(store, final[0])
    reconnect = (clock() - begin) // 1000
    for tree in final:
        probe(store, tree)
    return {
        "rate": round(len(latency) * 1e9 / elapsed, 2),
        "p50_us": percentile(latency, 50),
        "p95_us": percentile(latency, 95),
        "p99_us": percentile(latency, 99),
        "wait99_us": percentile(wait, 99),
        "service99_us": percentile(service, 99),
        "max_service_us": max(service),
        "commits": len(mixed),
        "overdue_5s": sum(t > 5_000_000 for t in wait),
        "mixed99_us": percentile(mixed, 99),
        "behind99_us": percentile(behind, 99),
        "read50_us": percentile(reads, 50),
        "read95_us": percentile(reads, 95),
        "read99_us": percentile(reads, 99),
        "reconnect_us": reconnect,
    }

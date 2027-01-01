"""Correctness tests. No server, DB drivers or timing thresholds required."""

import csv
import hashlib
import struct
import unittest
from contextlib import closing, redirect_stderr, redirect_stdout
from io import BytesIO, StringIO
from pathlib import Path
from tempfile import TemporaryDirectory

from adapters import Store
from compare import load_adapter, parse, report, write_csv
from workload import fixture, measure, percentile


def record(key, version):
    payload = bytes([key, version])
    head = struct.pack("<8sHHHHI", b"ACERBIN\0", 1, 3, 1, 0, len(payload))
    data = head + hashlib.sha256(head + payload).digest() + payload
    return struct.pack("<IqI", key, version, len(data)) + data


def sample():
    raw = b"BACEFIX1" + b"".join(record(i, 1) for i in range(1, 10))
    for version in (1, 2):
        raw += b"\x02" + record(1, version) + record(3, version)
        raw += b"\x01" + record(4, version) + b"\x01" + record(7, version)
    return raw


class ComparisonTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.data = fixture(BytesIO(sample()), 3, 2, 2)

    def test_trusted_adapter_can_run_partial_groups_and_reopen(self):
        path = self.root / "custom.py"
        path.write_text(
            'from adapters import Store\ndef create(directory): return Store("sqlite-dbapi", directory)\n'
        )
        with closing(load_adapter(path)(self.root)) as db:
            metrics = measure(db, self.data)
            self.assertEqual(metrics["commits"], 4)
            self.assertIn("reconnect_us", metrics)
            self.assertNotIn("reopen_us", metrics)
            self.assertEqual([r[1] for r in db.read(1)], [3, 1, 3])
            self.assertEqual([r[1] for r in db.read(7)], [3, 1, 1])
        with closing(Store("sqlite-dbapi", self.root)) as db:
            self.assertEqual(
                db.db.execute(
                    "SELECT name FROM sqlite_master WHERE type='table'"
                ).fetchall(),
                [],
            )

    def test_stale_batch_that_wrote_first_row_is_rejected(self):
        class Partial(Store):
            def commit(self, group):
                super().commit(((group[0][0],),))
                return False

        with (
            closing(Partial("sqlite-dbapi", self.root)) as db,
            self.assertRaisesRegex(ValueError, "Wrong owner"),
        ):
            measure(db, self.data)

    def test_checks_unchanged_item_of_last_owner_after_reopen(self):
        class Wrong(Store):
            def reopen(self):
                super().reopen()
                self.db.execute(f"UPDATE {self.table} SET revision=2 WHERE object_id=8")

        with (
            closing(Wrong("sqlite-dbapi", self.root)) as db,
            self.assertRaisesRegex(ValueError, "Wrong owner"),
        ):
            measure(db, self.data)

    def test_rejects_bad_checksum_truncation_and_trailing_bytes(self):
        raw = sample()
        for bad in (raw[:-1], raw + b"!", raw[:-1] + bytes([raw[-1] ^ 1])):
            with self.assertRaises(ValueError):
                fixture(BytesIO(bad), 3, 2, 2)

    def test_report_shows_losses_and_handles_zero_resolution(self):
        common = {"service99_us": 6, "mixed99_us": 8, "reopen_us": 42}
        rows = [
            dict(common, backend="journal-v3", rate=10, p99_us=20, read99_us=1),
            dict(common, backend="other", rate=20, p99_us=10, read99_us=0),
        ]
        with redirect_stdout(StringIO()) as output:
            report(rows)
        text = output.getvalue()
        self.assertIn("saves/s 0.50x", text)
        self.assertIn("ack99 2.00x", text)
        self.assertIn("warm99 n/a", text)

    def test_server_reconnect_is_separate_from_process_reopen(self):
        common = {
            "rate": 10,
            "p99_us": 5,
            "service99_us": 4,
            "mixed99_us": 2,
            "read99_us": 1,
        }
        rows = [
            dict(common, backend="journal-v3", reopen_us=420),
            dict(common, backend="mariadb", reconnect_us=80),
        ]
        path = self.root / "comparison.csv"
        write_csv(path, rows)
        with path.open(newline="") as data:
            saved = list(csv.DictReader(data))
        self.assertEqual(saved[0]["reconnect_us"], "")
        self.assertEqual(saved[1]["reopen_us"], "")
        with redirect_stdout(StringIO()) as output:
            report(saved)
        text = output.getvalue()
        self.assertIn("mariadb client reconnect + first tree read   80.0 us", text)
        self.assertIn(
            "journal-v3 process reopen + first player lookup   420.0 us", text
        )
        self.assertNotIn("mariadb process reopen", text)

    def test_small_latency_ratio_is_not_printed_as_zero(self):
        row = {
            "service99_us": 6,
            "mixed99_us": 8,
            "reopen_us": 42,
            "rate": 10,
            "p99_us": 5,
        }
        with redirect_stdout(StringIO()) as output:
            report(
                [
                    dict(row, backend="journal-v3", read99_us=5),
                    dict(row, backend="other", read99_us=2000),
                ]
            )
        self.assertIn("warm99 0.0025x", output.getvalue())

    def test_workload_limits_and_rank(self):
        self.assertEqual(percentile(range(1, 101), 99), 99)
        self.assertEqual(percentile([4, 2, 6], 50), 4)
        for flags in (
            ["--owners", "10000", "--waves", "2"],
            ["--group", "0"],
            ["--runs", "21"],
            ["--reads", "concurrent", "--backend", "sqlite-dbapi"],
            ["--reads", "warm-only", "--adapter", "test.py"],
        ):
            with redirect_stderr(StringIO()), self.assertRaises(SystemExit):
                parse(flags)


if __name__ == "__main__":
    unittest.main()

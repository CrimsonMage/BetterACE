"""Check the resource report independently of the private game assets."""

from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import os
import sys
import time
import unittest

from minute import measure, report, sample


class MinuteTests(unittest.TestCase):
    def setUp(self):
        self.rows = [
            dict(seconds=i / 5, ticks=40 * i, hz=100, rss_kib=1024 * (i + 1),
                 swap_kib=0, disk_write=0, disk_read=0)
            for i in range(300)
        ]

    def test_elapsed_cpu_and_sampled_extremes(self):
        output = StringIO()
        with redirect_stdout(output):
            report(self.rows)
        self.assertIn("Mean CPU cores 2.000", output.getvalue())
        self.assertIn("1.00 / 150.50 / 300.00", output.getvalue())

    def test_missing_samples_or_reset_are_rejected(self):
        with self.assertRaises(ValueError):
            report(self.rows[10:])
        with self.assertRaises(ValueError):
            report(self.rows[:100] + self.rows[105:])
        self.rows[100]["ticks"] = 0
        with self.assertRaises(ValueError):
            report(self.rows)

    def test_audit_counts_are_independent_of_disk_bytes(self):
        for i, row in enumerate(self.rows):
            row.update(transactions=2 * i, player_writes=i + 10)
        output = StringIO()
        with redirect_stdout(output):
            report(self.rows)
        self.assertIn("transactions 598", output.getvalue())
        self.assertIn("player_writes 299", output.getvalue())

    @unittest.skipUnless(sys.platform == "linux", "requires /proc")
    def test_live_process_and_incomplete_stream(self):
        proc = Path("/proc/self")
        identity = (proc / "stat").read_text().rsplit(")", 1)[1].split()[19]
        row = sample(proc, time.monotonic(), identity, os.sysconf("SC_CLK_TCK"))
        self.assertGreater(row["rss_kib"], 0)
        with self.assertRaisesRegex(ValueError, "changed"):
            sample(proc, time.monotonic(), "invalid", 100)
        with self.assertRaisesRegex(ValueError, "complete"):
            measure(os.getpid(), [])

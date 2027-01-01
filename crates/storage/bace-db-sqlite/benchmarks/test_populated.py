"""Check the report independently of Rust compilation or the test machine."""

import unittest
from contextlib import redirect_stdout
from io import StringIO

from populated import ROOT, summarize


class PopulatedResults(unittest.TestCase):
    def setUp(self):
        self.lines = (ROOT / "docs/journal-v5.csv").read_text(encoding="utf-8").splitlines()
        self.row = next(line for line in self.lines if line.startswith("journal,0,read,"))

    def test_both_published_series_cover_every_pair(self):
        for filename in ("journal-v5.csv", "journal-v5-contended.csv"):
            lines = (ROOT / "docs" / filename).read_text(encoding="utf-8").splitlines()
            with redirect_stdout(StringIO()):
                self.assertEqual(len(summarize(lines)), 64)

    def test_missing_duplicate_wrong_count_and_impossible_latency_fail(self):
        without = [line for line in self.lines if line != self.row]
        for lines in (without, self.lines + [self.row],
                      without + [self.row.replace(",500,", ",499,")],
                      without + ["journal,0,read,500,5000,8,10,13,11"]):
            with self.assertRaises(ValueError):
                summarize(lines)

    def test_report_uses_median_of_totals_in_ms(self):
        lines = [line for line in self.lines if not
                 (line.startswith("journal,") and ",read," in line)]
        for run, ms in enumerate([1, 12, 2, 8]):
            lines.append(f"journal,{run},read,500,{ms * 1000000},1,1,1,{ms * 1000000 - 499}")
        output = StringIO()
        with redirect_stdout(output):
            summarize(lines)
        read = next(line for line in output.getvalue().splitlines() if line.startswith("read "))
        self.assertEqual(read.split()[1], "5.00")

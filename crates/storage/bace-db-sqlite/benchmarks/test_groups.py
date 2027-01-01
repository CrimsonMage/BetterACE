"""Offline checks for the grouped-save benchmark."""
import unittest
from contextlib import redirect_stdout
from io import BytesIO, StringIO

from types import SimpleNamespace

from groups import PairedJournal, WIDTHS, fixture, measure, summarize


class MemoryStore:
    engine = "memory"

    def seed(self, rows):
        self.rows = {key: (rev, payload) for _, key, rev, payload in rows}

    def save(self, changes):
        if any(self.rows[key][0] != rev for key, rev, _ in changes):
            return False
        self.rows.update({key: (rev + 1, payload) for key, rev, payload in changes})
        return True

    def verify(self, changes):
        for key, rev, payload in changes:
            if self.rows[key] != (rev + 1, payload):
                raise ValueError("Wrong player")

    def reopen(self):
        pass


class GroupTests(unittest.TestCase):
    def setUp(self):
        self.seeds = [(n, n, 2, b"initial") for n in range(500)]
        self.waves = [[(n, rev, bytes([rev])) for n in range(500)] for rev in range(2, 18)]

    def test_rotates_sizes_and_counts_short_final_commit(self):
        results = measure(MemoryStore(), self.seeds, self.waves)
        self.assertEqual([r[2] for r in results[::4]], list(WIDTHS))
        self.assertEqual([r[4] for r in results[:4]], [500, 125, 63, 32])
        with redirect_stdout(StringIO()):
            summarize(results, ["memory"])
        for bad in (results[:-1], results + [results[0]]):
            with self.assertRaises(ValueError):
                summarize(bad, ["memory"])

    def test_partial_stale_write_and_lost_last_save_fail_verification(self):
        class Partial(MemoryStore):
            def save(self, changes):
                if not super().save(changes):
                    super().save(changes[:1])
                    return False
                return True

        class Lost(MemoryStore):
            def reopen(self):
                self.rows[499] = (17, b"old")

        for store in (Partial(), Lost()):
            with self.assertRaisesRegex(ValueError, "Wrong player"):
                measure(store, self.seeds, self.waves)

    def test_unknown_fixture_cannot_seed(self):
        with self.assertRaisesRegex(ValueError, "Unknown"):
            fixture(BytesIO(b"BACEFIX1"))

    def test_service_handoff_checks_each_turn_and_child_success(self):
        child = SimpleNamespace(stdin=StringIO(), stdout=StringIO(
            "turn,0,0\ngroups,cp05,0,1,500,500,9,1,2,3\nturn,0,1\n"), wait=lambda: 0)
        paired = PairedJournal(child)
        paired.wait(0, 0)
        paired.resume(0, 0)
        self.assertEqual(child.stdin.getvalue(), "turn,0,0\n")
        paired.wait(0, 1)
        self.assertEqual(paired.finish(), [["cp05", "0", "1", "500", "500", "9", "1", "2", "3"]])
        for message in ("turn,0,4\n", ""):
            child.stdout = StringIO(message)
            with self.assertRaises(ValueError):
                paired.wait(0, 1)
        child.stdout = StringIO("turn,3,8\n")
        with self.assertRaises(ValueError):
            paired.finish()
        child.wait = lambda: 1
        with self.assertRaises(RuntimeError):
            paired.finish()

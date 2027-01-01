"""Offline checks for tools/benchmark-guard.py. No systemd changes or load."""

from pathlib import Path
from runpy import run_path
from tempfile import TemporaryDirectory
import unittest


guard = run_path(str(Path(__file__).with_name("benchmark-guard.py")))
GIB = guard["GIB"]


class GuardTests(unittest.TestCase):
    def test_preflight_keeps_extra_ram_when_swap_is_nearly_full(self):
        check = guard["check_headroom"]
        quiet = {"memory": 0, "io": 0, "cpu": 0}
        check(10 * GIB, 2 * GIB, 6 * GIB, quiet)
        with self.assertRaisesRegex(RuntimeError, "12 GiB"):
            check(12 * GIB - 1, 2 * GIB - 1, 6 * GIB, quiet)
        check(12 * GIB, 0, 6 * GIB, quiet)

    def test_elevated_pressure_can_block_an_otherwise_roomy_launch(self):
        for resource, percent in (("memory", 2), ("io", 15), ("cpu", 75)):
            pressure = {"memory": 0, "io": 0, "cpu": 0}
            pressure[resource] = percent
            with self.subTest(resource=resource), self.assertRaisesRegex(RuntimeError, resource):
                guard["check_headroom"](32 * GIB, 4 * GIB, 6 * GIB, pressure)

    def test_cannot_run_without_all_three_controls(self):
        with TemporaryDirectory() as temp:
            scope = Path(temp, guard["UNIT"])
            scope.mkdir()
            values = {"cpu.max": "800000 100000", "memory.high": str(6 * GIB),
                      "memory.swap.max": "0"}
            for field, value in values.items():
                (scope / field).write_text(value)
            verify = guard["verify_scope"]
            verify(scope, 6 * GIB, 800)
            for field, value in values.items():
                (scope / field).write_text("max 100000" if field == "cpu.max" else "max")
                with self.subTest(field=field), self.assertRaises(RuntimeError):
                    verify(scope, 6 * GIB, 800)
                (scope / field).write_text(value)


if __name__ == "__main__":
    unittest.main()

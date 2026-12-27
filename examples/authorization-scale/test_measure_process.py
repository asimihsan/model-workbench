# SPDX-License-Identifier: MPL-2.0
"""Regression tests for the benchmark's resource conclusions."""

import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import measure_process


@unittest.skipUnless(sys.platform == "linux", "requires Linux pidfd and wait4")
class DeadlineTests(unittest.TestCase):
    def test_completion_observed_after_deadline_is_inconclusive(self) -> None:
        clock = iter((0.0, 0.0, 1.25))
        ready = SimpleNamespace(register=lambda *_: None, poll=lambda *_: [(1, 1)])
        with (
            tempfile.TemporaryDirectory() as temporary,
            patch.object(measure_process, "time", SimpleNamespace(monotonic=lambda: next(clock))),
            patch.object(measure_process.select, "poll", return_value=ready),
        ):
            path = Path(temporary)
            result = measure_process.run_process(
                [sys.executable, "-c", "pass"], path, path / "out", path / "err", 1
            )
        self.assertEqual(result.exit_code, 0)
        self.assertEqual(result.limit, "wall_cutoff")
        self.assertEqual(result.wall_seconds, 1.25)


if __name__ == "__main__":
    unittest.main()

# SPDX-License-Identifier: MPL-2.0
"""Verify that strict qualification retains every trial before rejecting a cutoff."""

import json
import sys
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest import TestCase, skipUnless
from unittest.mock import patch

from compare_performance import main, sha256
from generate import LEVELS
from repaired_counts import repaired_counts


@skipUnless(sys.platform == "linux", "Linux CPU affinity and resource accounting")
class AuthorizationCompletionTest(TestCase):
    def test_strict_completion_rejects_a_cutoff_even_at_full_counts(self) -> None:
        tiny_states, tiny_edges = repaired_counts(LEVELS["tiny"])
        states, transitions = repaired_counts(LEVELS["medium"])
        tiny = {"outcome": "holds", "states": tiny_states, "transitions": tiny_edges}
        medium = {"outcome": "holds", "states": states, "transitions": transitions}
        cutoff = medium | {"outcome": "work_cutoff"}
        tlc = {"outcome": "holds", "distinct_states": states, "states_generated": transitions + 1}

        with TemporaryDirectory() as temporary:
            directory = Path(temporary)
            java, jar, cli = (directory / name for name in ("java", "tlc.jar", "workbench"))
            for path in (java, jar, cli):
                path.write_bytes(b"fixture")
            output = directory / "evidence"
            argv = [
                "compare_performance.py",
                "--scope",
                "medium",
                "--java",
                str(java),
                "--jar",
                str(jar),
                "--workbench",
                str(cli),
                "--revision",
                "1" * 40,
                "--output",
                str(output),
                "--repeat",
                "2",
                "--require-exhaustion",
            ]
            with (
                patch("compare_performance.sys.argv", argv),
                patch("compare_performance.os.sched_getaffinity", return_value={0}),
                patch("compare_performance.os.sched_setaffinity"),
                patch("compare_performance.TLC_SHA256", sha256(jar)),
                patch("compare_performance.platform.platform", return_value="fixture Linux"),
                patch(
                    "compare_performance.subprocess.run",
                    return_value=CompletedProcess([str(java), "-version"], 0, stderr="mock Java"),
                ),
                patch("compare_performance.run_workbench", side_effect=[tiny, cutoff, medium]),
                patch("compare_performance.run_tlc", return_value=tlc),
                self.assertRaisesRegex(SystemExit, "1 authorization trials did not exhaust"),
            ):
                main()

            receipt = json.loads((output / "benchmark.json").read_text())
            self.assertTrue(receipt["require_exhaustion"])
            rows = [json.loads(line) for line in (output / "trials.jsonl").read_text().splitlines()]
            self.assertEqual(
                [(row["trial"], row["arm"], row["outcome"]) for row in rows],
                [
                    (0, "tlc", "holds"),
                    (0, "workbench", "work_cutoff"),
                    (1, "workbench", "holds"),
                    (1, "tlc", "holds"),
                ],
            )

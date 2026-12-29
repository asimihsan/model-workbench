"""Regression controls for incomplete external and native experiments."""

import shutil
import tempfile
import unittest
from collections.abc import Sequence
from pathlib import Path
from typing import Any
from unittest.mock import patch

from benchmark_rounds import EXTENDED, check_completion_boundary, sample
from check_apalache import Case
from check_rounds import MODEL
from check_tlc import Query
from measure_process import Measurement
from round_apalache_controls import check_case
from round_external_graph import MODULE


def child(limit: str | None, error: str = "") -> Measurement:
    return Measurement(-9 if limit is not None else int(bool(error)), limit, 1, 1, 0, 2, 2, 3)


class CompletionTests(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.case = Case(Query("WeakTwo", "Agreement"), 11, True)

    def apalache(
        self, measurement: Measurement, error: str = "", *, retain: bool = True
    ) -> dict[str, Any]:
        def measured(
            _args: Sequence[str | Path],
            _cwd: Path,
            stdout: Path,
            stderr: Path,
            _seconds: float,
            _rss: int,
        ) -> Measurement:
            stdout.write_text("")
            stderr.write_text(error)
            return measurement

        with patch("round_apalache_controls.run_process", measured):
            return check_case(
                Path("java"),
                Path("apalache.jar"),
                None,
                self.root,
                self.case,
                MODULE.read_text(),
                retain_cutoff=retain,
            )

    def test_external_limit_before_startup_banner_stays_incomplete(self) -> None:
        result = self.apalache(child("wall_cutoff"))
        self.assertEqual(result["outcome"], "wall_cutoff")
        self.assertNotIn("actions", result)

    def test_external_unsampled_peak_remains_inconclusive(self) -> None:
        self.assertEqual(self.apalache(child("rss_inconclusive"))["outcome"], "rss_inconclusive")

    def test_java_heap_exhaustion_has_its_own_boundary(self) -> None:
        error = "Exception in thread java.lang.OutOfMemoryError: Java heap space"
        result = self.apalache(child(None, error), error)
        self.assertEqual(result["outcome"], "java_heap_cutoff")

    def test_diagnostic_is_not_a_cutoff_or_success(self) -> None:
        with self.assertRaisesRegex(ValueError, "Unexpected Apalache version"):
            self.apalache(child(None, "diagnostic"), "diagnostic")

    def test_strict_control_rejects_a_cutoff(self) -> None:
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.apalache(child("wall_cutoff"), retain=False)

    def test_native_limit_with_no_serialized_report_stays_incomplete(self) -> None:
        shutil.copyfile(MODEL, self.root / MODEL.name)
        with patch("benchmark_rounds.run_process", return_value=child("rss_cutoff")):
            result = sample(
                Path("workbench"),
                self.root,
                "a" * 40,
                "ThreeFree",
                "Agreement",
                EXTENDED,
                retain_cutoff=True,
            )
        self.assertEqual(result["verdict"], "cutoff")
        self.assertEqual(result["check"]["limit"], "rss_cutoff")
        self.assertNotIn("stats", result)

    def test_native_unsampled_peak_remains_inconclusive(self) -> None:
        shutil.copyfile(MODEL, self.root / MODEL.name)
        with patch("benchmark_rounds.run_process", return_value=child("rss_inconclusive")):
            result = sample(
                Path("workbench"),
                self.root,
                "a" * 40,
                "ThreeFree",
                "Agreement",
                EXTENDED,
                retain_cutoff=True,
            )
        self.assertEqual(result["verdict"], "unresolved")
        self.assertEqual(result["check"]["limit"], "rss_inconclusive")


class BoundaryTests(unittest.TestCase):
    def test_matching_graph_counts_do_not_imply_completion(self) -> None:
        stats = {"work": "100", "states": "36614", "named_edges": "81935"}
        baseline = {"verdict": "holds", "stats": stats}
        revision = "a" * 40
        for short_verdict, short_exit, short_limit, failure in (
            ("cutoff", 3, None, False),
            ("holds", 0, None, True),
            ("cutoff", -9, "wall_cutoff", True),
        ):
            with self.subTest(verdict=short_verdict, limit=short_limit):
                short = {
                    "verdict": short_verdict,
                    "check": {"limit": short_limit, "exit_code": short_exit},
                    "stats": {**stats, "work": "99"},
                }
                exact = {**baseline, "check": {"limit": None, "exit_code": 0}}
                with tempfile.TemporaryDirectory() as folder:
                    root = Path(folder)
                    shutil.copyfile(MODEL, root / MODEL.name)
                    with patch("benchmark_rounds.sample", side_effect=[short, exact]) as run:
                        if failure:
                            with self.assertRaisesRegex(ValueError, "completion boundary at 99"):
                                check_completion_boundary(
                                    Path("workbench"), root, revision, baseline
                                )
                        else:
                            self.assertEqual(
                                check_completion_boundary(
                                    Path("workbench"), root, revision, baseline
                                ),
                                [short, exact],
                            )
                            self.assertEqual(
                                [call.args[-1] for call in run.call_args_list], [99, 100]
                            )


if __name__ == "__main__":
    unittest.main()

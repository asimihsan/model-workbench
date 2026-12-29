# SPDX-License-Identifier: MPL-2.0
"""Verify measured shared-CLI runs identify the same exhaustive investigation."""

import hashlib
import json
import tempfile
import unittest
from pathlib import Path
from typing import Any, override
from unittest.mock import patch

from compare_shared_cli import WORK_LIMIT, Case, ordered_arms, run_case, validate_report
from measure_process import Measurement

REVISION = "a" * 40
CASE = Case("model Stub {}", "S", ("First", "Second"), (4, 7), 2)
SOURCE = hashlib.sha256(CASE.source.encode()).hexdigest()


def report() -> dict[str, Any]:
    return {
        "schema": "model-workbench/check-selection/v1",
        "engine": {"revision": REVISION},
        "source_sha256": SOURCE,
        "diagnostic": None,
        "request": {
            "solver": "exhaustive",
            "work_limit_scope": "per_query",
            "work_limit": str(WORK_LIMIT),
            "selection": {
                "filters": {"scenarios": ["S"], "properties": list(CASE.properties)},
                "missing_combinations": "0",
            },
        },
        "rows": [
            {
                "status": "checked",
                "query": {"scenario": "S", "property": name},
                "result": {
                    "source_sha256": SOURCE,
                    "selection": {"scenario": "S", "property": name},
                    "verdict": "holds",
                    "solver": {"selected": "exhaustive"},
                    "work_limit": str(WORK_LIMIT),
                    "evidence": {
                        "kind": "exhaustive",
                        "coverage": "labeled",
                        "witness": None,
                        "lasso": None,
                        "stats": {"work": "35", "states": "4", "named_edges": "7"},
                    },
                },
            }
            for name in CASE.properties
        ],
        "totals": {
            "queries": "2",
            "completed": "2",
            "passed": "2",
            "cutoffs": "0",
            "failed": "0",
            "diagnostics": "0",
            "no_admissible_configuration": "0",
        },
    }


class SharedCliCampaignTests(unittest.TestCase):
    @override
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name) / "case"

    def test_refuses_reordered_rows_cutoffs_and_wrong_graph_even_when_both_arms_agree(self) -> None:
        self.assertEqual(validate_report(report(), CASE, REVISION, SOURCE), [35, 35])
        for change in ("order", "cutoff", "edge", "limit", "revision", "totals"):
            document = report()
            if change == "order":
                document["rows"].reverse()
            elif change == "cutoff":
                document["rows"][0]["result"]["verdict"] = "cutoff"
            elif change == "edge":
                document["rows"][0]["result"]["evidence"]["stats"]["named_edges"] = "8"
            elif change == "limit":
                document["request"]["work_limit"] = "2"
            elif change == "revision":
                document["engine"]["revision"] = "b" * 40
            else:
                document["totals"]["passed"] = "0"
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_report(document, CASE, REVISION, SOURCE)

    def test_interleaves_processes_and_rejects_different_logical_work(self) -> None:
        seen = []

        def process(
            command: list[str],
            _directory: Path,
            stdout: Path,
            stderr: Path,
            _seconds: int,
            _rss: int,
        ) -> Measurement:
            self.assertIn("--json", command)
            self.assertNotIn("--json-v2", command)
            shared = "--share-safety" in command
            seen.append("shared" if shared else "isolated")
            document = report()
            if shared and self.directory.name == "disagreement":
                document["rows"][1]["result"]["evidence"]["stats"]["work"] = "36"
            stdout.write_text(json.dumps(document))
            stderr.touch()
            return Measurement(0, None, 1.0, 0.7, 0.1, 4096, 4096, 1024)

        with patch("compare_shared_cli.run_process", side_effect=process):
            measured = run_case(Path("/example/workbench"), REVISION, self.directory, CASE)
            self.assertEqual(seen, [*ordered_arms(0), *ordered_arms(1)])
            self.assertEqual(measured["shared"]["completed"], 2)
            self.directory = self.directory.with_name("disagreement")
            with self.assertRaisesRegex(ValueError, "changed the ordinary CLI report"):
                run_case(Path("/example/workbench"), REVISION, self.directory, CASE)

            last = json.loads((self.directory / "trials.jsonl").read_text().splitlines()[-1])
            self.assertEqual(last["arm"], "shared")
            self.assertNotIn("logical_work", last)

    def test_non_object_receipt_retains_the_rejected_measurement(self) -> None:
        def process(
            _command: list[str],
            _directory: Path,
            stdout: Path,
            stderr: Path,
            _seconds: int,
            _rss: int,
        ) -> Measurement:
            stdout.write_text("[]")
            stderr.touch()
            return Measurement(0, None, 1.0, 0.7, 0.1, 4096, 4096, 1024)

        with (
            patch("compare_shared_cli.run_process", side_effect=process),
            self.assertRaisesRegex(ValueError, "wrong schema"),
        ):
            run_case(Path("/example/workbench"), REVISION, self.directory, CASE)
        (trial,) = (self.directory / "trials.jsonl").read_text().splitlines()
        self.assertNotIn("logical_work", json.loads(trial))

    def test_limit_is_retained_and_cannot_enter_the_timing_distribution(self) -> None:
        cutoff = Measurement(-9, "wall_cutoff", 60, 55, 1, 4096, 4096, 1024)
        with (
            patch("compare_shared_cli.run_process", return_value=cutoff),
            self.assertRaisesRegex(RuntimeError, "did not complete"),
        ):
            run_case(Path("/example/workbench"), REVISION, self.directory, CASE)
        (trial,) = (self.directory / "trials.jsonl").read_text().splitlines()
        self.assertEqual(json.loads(trial)["measurement"]["limit"], "wall_cutoff")


if __name__ == "__main__":
    unittest.main()

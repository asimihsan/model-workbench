# SPDX-License-Identifier: MPL-2.0
"""Bounded checks for parallel batch measurement and report identity."""

import json
import tempfile
import unittest
from collections import Counter
from collections.abc import Callable, Sequence
from itertools import pairwise
from pathlib import Path
from typing import Any
from unittest.mock import patch

from compare_parallel_cli import (
    TRIALS,
    WORK_LIMIT,
    RowArrival,
    arm_order,
    campaign_source,
    run_case,
    verify_report,
    workloads,
)
from measure_process import Measurement

REVISION = "a" * 40
DIGEST = "b" * 64


def report(case_name: str, *, combined: bool = False) -> dict[str, Any]:
    case = workloads(combined=combined)[case_name]
    count = len(case.queries)
    rows = []
    for query in case.queries:
        selection = {"scenario": query.scenario, "property": query.property}
        if query.scenario in ("ParallelA", "ParallelB"):
            selection["bindings"] = [
                {
                    "name": "delegatePromotion",
                    "value": {"kind": "bool", "value": query.scenario == "ParallelB"},
                },
                {"name": "reviewPromotion", "value": {"kind": "bool", "value": False}},
            ]
        rows.append(
            {
                "query": selection,
                "status": "checked",
                "result": {
                    "source_sha256": DIGEST,
                    "selection": selection,
                    "verdict": "holds",
                    "solver": {"selected": "exhaustive"},
                    "evidence": {
                        "kind": "exhaustive",
                        "coverage": "labeled",
                        "witness": None,
                        "lasso": None,
                        "stats": {
                            "states": str(query.graph[0]),
                            "named_edges": str(query.graph[1]),
                            "work": "20",
                        },
                    },
                },
            }
        )
    return {
        "schema": "model-workbench/check-selection/v1",
        "diagnostic": None,
        "source_sha256": DIGEST,
        "engine": {"revision": REVISION},
        "request": {
            "solver": "exhaustive",
            "work_limit_scope": "per_query",
            "work_limit": str(WORK_LIMIT),
            "selection": {
                "filters": {"scenarios": list(case.scenarios), "properties": list(case.properties)},
                "missing_combinations": str(len(case.scenarios) * len(case.properties) - count),
            },
        },
        "rows": rows,
        "totals": {
            "queries": str(count),
            "completed": str(count),
            "passed": str(count),
            "failed": "0",
            "cutoffs": "0",
            "diagnostics": "0",
            "no_admissible_configuration": "0",
        },
    }


class ParallelMeasurementTests(unittest.TestCase):
    def test_first_row_requires_a_complete_object(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "stream"
            row = RowArrival(output)
            output.write_bytes(b'{"rows":[')
            row.sample(0.01)
            self.assertIsNone(row.seconds)
            output.write_bytes(b'{"rows":[{"query":{"property":"P"}')
            row.sample(0.05)
            self.assertIsNone(row.seconds)
            output.write_bytes(b'{"rows":[{"query":{"property":"P"}}')
            row.sample(0.09)
            self.assertEqual(row.seconds, 0.09)
            row.sample(0.2)
            self.assertEqual(row.seconds, 0.09)

    def test_every_position_and_predecessor_is_balanced(self) -> None:
        for combined in (False, True):
            orders = [arm_order(trial, combined=combined) for trial in range(TRIALS)]
            self.assertTrue(all(len(set(position)) == 4 for position in zip(*orders, strict=True)))
            counts = Counter(neighbor for order in orders for neighbor in pairwise(order))
            self.assertEqual(len(counts), 12)
            self.assertEqual(set(counts.values()), {1})

    def test_combined_campaign_defines_two_complete_adjacent_groups(self) -> None:
        original = campaign_source()
        combined = campaign_source(combined=True)
        self.assertTrue(combined.startswith(original.removesuffix("}\n") + "  scenario ParallelA"))
        self.assertTrue(combined.endswith("  check AccessIsLocal in ParallelB expect holds\n}\n"))
        case = workloads(combined=True)["grouped-scenarios"]
        self.assertEqual(
            [query.scenario for query in case.queries], ["ParallelA"] * 4 + ["ParallelB"] * 4
        )
        self.assertEqual(
            verify_report(report("grouped-scenarios", combined=True), case, REVISION, DIGEST),
            [20] * 8,
        )

    def test_rejects_reordered_rows_and_missing_queries(self) -> None:
        case_name = "mixed-scenarios"
        case = workloads()[case_name]
        original = report(case_name)
        self.assertEqual(verify_report(original, case, REVISION, DIGEST), [20] * 7)
        original["rows"].reverse()
        with self.assertRaisesRegex(ValueError, "row order"):
            verify_report(original, case, REVISION, DIGEST)
        original["rows"].reverse()
        original["rows"].pop()
        with self.assertRaises(ValueError):
            verify_report(original, case, REVISION, DIGEST)

    def test_campaign_keeps_exact_bytes_and_catches_distinct_work(self) -> None:
        def fake_process(
            command: Sequence[str | Path],
            _directory: Path,
            stdout: Path,
            stderr: Path,
            _seconds: float,
            _rss: int | None,
            *,
            observe_stdout: Callable[[float], None],
        ) -> Measurement:
            candidate = report(case_name, combined=combined)
            if (
                fault
                and command[-2:] == ["--jobs", "4"]
                and (not combined or "--share-safety" in command)
            ):
                candidate["rows"][0]["result"]["evidence"]["stats"]["work"] = "21"
            stdout.write_text(json.dumps(candidate, separators=(",", ":")), encoding="utf-8")
            stderr.write_bytes(b"")
            observe_stdout(0.125)
            return Measurement(0, None, 0.5, 0.75, 0.1, 1024, 1000, 200)

        for combined, case_name in ((False, "shared-scenario"), (True, "grouped-scenarios")):
            model = workloads(combined=combined)[case_name]
            for fault in (False, True):
                with (
                    self.subTest(fault=fault, combined=combined),
                    tempfile.TemporaryDirectory() as temporary,
                    patch("compare_parallel_cli.run_process", side_effect=fake_process),
                ):
                    directory = Path(temporary) / "reports"
                    if fault:
                        with self.assertRaisesRegex(ValueError, "changed with the execution mode"):
                            run_case(
                                ["fake"], directory, model, REVISION, DIGEST, combined=combined
                            )
                    else:
                        results = run_case(
                            ["fake"], directory, model, REVISION, DIGEST, combined=combined
                        )
                        self.assertEqual(results["four"]["first_row_seconds_median"], 0.125)
                        rows = (directory / "trials.jsonl").read_text().splitlines()
                        self.assertEqual(len(rows), 16)
                        if combined:
                            combined_rows = [json.loads(row) for row in rows if '"combined"' in row]
                            self.assertEqual(len(combined_rows), 4)
                            for row in combined_rows:
                                self.assertEqual(
                                    row["mode_flags"], ["--share-safety", "--jobs", "4"]
                                )


if __name__ == "__main__":
    unittest.main()

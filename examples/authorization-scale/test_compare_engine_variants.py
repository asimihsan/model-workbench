# SPDX-License-Identifier: MPL-2.0
"""Regression controls for accepting a paired authorization measurement."""

import json
import tempfile
import unittest
from pathlib import Path

from compare_engine_variants import CASES, expected_selection, semantic_report


class PairedReports(unittest.TestCase):
    def test_scope_bindings_and_work_embedding_are_required(self) -> None:
        case = CASES[2]
        result = {
            "selection": expected_selection(case),
            "coverage": "labeled",
            "expectation": "holds",
            "judgement": "unresolved",
            "verdict": "cutoff",
            "has_witness": False,
            "instance": None,
            "stats": {
                "candidates_started": "1",
                "admissible_instances": "1",
                "states": "4087",
                "named_edges": "6482",
                "work": "25000000",
                "structural_work": "298",
                "transition_work": "24999702",
            },
        }
        report = {
            "engine": {"revision": "a" * 40, "version": "0.1.0"},
            "evidence": {
                kind: {"status": "not_requested"} for kind in ("diagram", "instance", "trace")
            },
            "result": result,
        }
        serialized = json.dumps(report)
        with tempfile.TemporaryDirectory() as root:
            run = Path(root) / "workbench.json"
            run.write_text(serialized)
            self.assertEqual(json.loads(semantic_report(run, case))["engine"], {"version": "0.1.0"})
            for field, replacement in (
                (
                    '"selfGrant", "value": {"kind": "bool", "value": false}',
                    '"selfGrant", "value": {"kind": "bool", "value": 0}',
                ),
                ('"structural_work": "298"', '"structural_work": "1"'),
                ('"candidates_started": "1"', '"candidates_started": "0"'),
                ('"states": "4087"', '"states": "0"'),
            ):
                with self.subTest(field=field):
                    self.assertIn(field, serialized)
                    run.write_text(serialized.replace(field, replacement, 1))
                    with self.assertRaises(ValueError):
                        semantic_report(run, case)

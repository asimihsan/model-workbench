"""Regression controls for the public solver selection benchmark."""

import hashlib
import json
import platform
import shlex
from itertools import product
from pathlib import Path
from runpy import run_path
from tempfile import TemporaryDirectory
from unittest import TestCase, skipUnless
from unittest.mock import patch

BENCH = run_path(str(Path(__file__).resolve().parent / "forgejo/compare-structural-selection.py"))


class StructuralSelectionBenchmarkTests(TestCase):
    def test_interleaving_balances_positions_and_precedences(self) -> None:
        orders = [BENCH["trial_order"](trial) for trial in range(6)]
        self.assertEqual(len(set(orders)), 6)
        for mode in BENCH["MODES"]:
            self.assertEqual(sorted(row.index(mode) for row in orders), [0, 0, 1, 1, 2, 2])

    def test_campaign_deadline_bounds_child_wait(self) -> None:
        allowance = BENCH["child_wall_allowance"]
        with patch("time.monotonic", return_value=25.25):
            self.assertEqual(allowance(15, None), 15)
            self.assertEqual(allowance(15, 50), 15)
            self.assertEqual(allowance(15, 26), 0.75)
            with self.assertRaisesRegex(TimeoutError, "campaign reached its wall limit"):
                allowance(15, 25.25)

    def test_penalty_uses_paired_completions_and_reports_misses(self) -> None:
        sample = BENCH["Sample"]
        metrics = {
            "user_seconds": 0.02,
            "system_seconds": 0.01,
            "peak_rss_kib": 2500,
            "sampled_child_peak_kib": 1200,
        }
        rows = [
            sample(0, "exhaustive", "exhaustive", "holds", 2.0, metrics, None),
            sample(0, "owned", "owned", "holds", 1.0, metrics, None),
            sample(0, "auto", "owned", "holds", 1.25, metrics, None),
            sample(1, "exhaustive", "exhaustive", "holds", 0.5, metrics, None),
            sample(1, "owned", "owned", "cutoff", 0.1, metrics, None),
            sample(1, "auto", None, "wall_cutoff", 5.0, metrics, None),
        ]
        summary = BENCH["summarize"](rows, "holds")
        self.assertEqual(summary["median_selection_penalty"], 1.25)
        self.assertEqual(summary["auto_missed_completions"], [1])
        self.assertEqual(summary["modes"]["auto"]["wall_seconds"], {"median": 1.25, "p95": 1.25})
        self.assertEqual(summary["modes"]["auto"]["peak_rss_kib"]["median"], 2500)
        self.assertEqual(summary["modes"]["auto"]["sampled_child_peak_rss_kib"]["samples"], 1)

    def test_rejects_unchecked_or_wrong_phase_contradiction(self) -> None:
        case = next(case for case in BENCH["CASES"] if case.name == "tiny-inconsistent-facts")
        revision, source = "a" * 40, "b" * 64
        budget = {"kind": "verified", "version": 1, "used": "30"}
        evidence = {
            "kind": "structural_sat",
            "basis": {"kind": "checked_contradiction", "phase": "facts"},
            "work": {
                "budget": budget,
                "target": {"limit": "100", "used": "4"},
                "facts": {"limit": "96", "used": "6"},
                "typed_verification": None,
                "proof_verification": {"limit": "90", "used": "20"},
            },
        }
        result = {
            "selection": {"scenario": case.scenario, "property": case.property},
            "solver": {"requested": "owned", "selected": "owned"},
            "source_sha256": source,
            "work_limit": "100",
            "verdict": "no_admissible_configuration",
            "judgement": None,
            "instance": None,
            "evidence": evidence,
        }
        report = {
            "schema": "model-workbench/check/v2",
            "status": "checked",
            "engine": {"revision": revision},
            "source_sha256": source,
            "request": {
                "scenario": case.scenario,
                "property": case.property,
                "solver": "owned",
                "work_limit": "100",
            },
            "result": result,
        }
        verify = BENCH["verify"]
        self.assertEqual(
            verify(report, revision, case, source, "owned", 100, 2),
            ("no_admissible_configuration", "owned"),
        )
        phases = evidence["work"]
        original = phases["target"]
        phases["target"] = None
        budget["used"] = "26"
        with self.assertRaisesRegex(ValueError, "work phases"):
            verify(report, revision, case, source, "owned", 100, 2)
        phases["target"] = original
        budget["used"] = "30"
        evidence["basis"]["phase"] = "target"
        with self.assertRaisesRegex(ValueError, "checked contradiction"):
            verify(report, revision, case, source, "owned", 100, 2)
        evidence["basis"] = {"kind": "reported_contradiction", "phase": "facts"}
        with self.assertRaisesRegex(ValueError, "checked contradiction"):
            verify(report, revision, case, source, "owned", 100, 2)

    def test_publication_witness_requires_both_rules_and_the_full_scope(self) -> None:
        verify = BENCH["WITNESSES"]["verify_publication"]
        with self.assertRaisesRegex(ValueError, "wrong publication scope"):
            verify({})
        teams = ("News", "Books", "Sports", "Arts", "Science", "Travel")
        operations = ("Publish", "Review", "Stage", "Archive", "Read", "Edit")
        grants: list[dict[str, object]] = []
        instance = {
            "scope": {
                "Team": teams,
                "Operation": operations,
                "Grant": [f"Granted({team}, {op})" for team, op in product(teams, operations)],
            },
            "bindings": [{"name": "grants", "value": {"kind": "set", "value": grants}}],
        }
        verify(instance)
        grants.append(
            {"kind": "atom", "value": {"sort": "Grant", "name": "Granted(News, Publish)"}}
        )
        with self.assertRaisesRegex(ValueError, "publication without review"):
            verify(instance)
        grants.append({"kind": "atom", "value": {"sort": "Grant", "name": "Granted(News, Review)"}})
        with self.assertRaisesRegex(ValueError, "review without staging"):
            verify(instance)

    @skipUnless(platform.system() == "Linux", "per-child measurement requires Linux")
    def test_a_child_process_reports_metrics_for_a_completed_check(self) -> None:
        case = next(case for case in BENCH["CASES"] if case.name == "tiny-inconsistent-facts")
        source = hashlib.sha256((BENCH["ROOT"] / case.source).read_bytes()).hexdigest()
        revision = "a" * 40
        for implicit in (False, True):
            requested = None if implicit else "auto"
            result = {
                "schema": "model-workbench/check/v2",
                "engine": {"revision": revision},
                "source_sha256": source,
                "request": {
                    "scenario": "S",
                    "property": "Valid",
                    "solver": requested,
                    "work_limit": "100",
                },
                "status": "checked",
                "result": {
                    "source_sha256": source,
                    "selection": {"scenario": "S", "property": "Valid"},
                    "solver": {"requested": requested, "selected": "exhaustive"},
                    "work_limit": "100",
                    "verdict": "no_admissible_configuration",
                    "judgement": None,
                    "instance": None,
                    "evidence": {"kind": "exhaustive_no_instance"},
                },
            }
            with TemporaryDirectory() as tmp:
                directory = Path(tmp)
                child = directory / "workbench-stub"
                child.write_text(
                    "#!/bin/sh\n"
                    "seen=false\n"
                    'for arg do [ "$arg" != --solver ] || seen=true; done\n'
                    f'[ "$seen" = {"false" if implicit else "true"} ] || exit 42\n'
                    f"printf '%s\\n' {shlex.quote(json.dumps(result))}\nexit 2\n"
                )
                child.chmod(0o700)
                sample = BENCH["measure"](
                    child,
                    revision,
                    case,
                    source,
                    "auto",
                    0,
                    100,
                    5,
                    directory,
                    default_auto=implicit,
                )
                self.assertEqual(sample.verdict, "no_admissible_configuration")
                self.assertIsNone(sample.metrics["limit"])
                self.assertGreater(sample.metrics["peak_rss_kib"], 0)
                self.assertEqual(sample.metrics["exit_code"], 2)

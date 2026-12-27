#!/usr/bin/env python3
"""Contracts for benchmark ordering and semantic equivalence checks."""

import argparse
import unittest

from dense_storage_matrix import Case, LabReport, plan, repeat_count, summarize


class MatrixTests(unittest.TestCase):
    def test_groups_are_interleaved_and_heavy_repetitions_are_explicit(self) -> None:
        cases = plan(["small", "heavy"], {"heavy"})
        self.assertEqual(len(cases), 12)
        for group in range(3):
            for workload in ("small", "heavy"):
                pair = [c for c in cases if c.group == group and c.workload == workload]
                self.assertEqual({c.storage for c in pair}, {"auto", "generic"})
                self.assertEqual({c.repeat for c in pair}, {3 if workload == "heavy" else 10})
        self.assertNotEqual(cases[0].storage, cases[4].storage)
        self.assertEqual(len({c.filename for c in cases}), len(cases))

    def test_baseline_only_joins_compatible_ids_and_rotates_order(self) -> None:
        cases = plan(["old", "new"], set(), {"old"})
        self.assertEqual(len(cases), 15)
        self.assertEqual(sum(c.storage == "baseline" for c in cases), 3)
        self.assertFalse(any(c.storage == "baseline" and c.workload == "new" for c in cases))
        first = [
            next(c.storage for c in cases if c.group == g and c.workload == "old") for g in range(3)
        ]
        self.assertEqual(set(first), {"baseline", "generic", "auto"})

    def test_custom_repetitions_preserve_case_identity_and_interleaving(self) -> None:
        default = plan(["old", "new"], {"new"}, {"old"})
        custom = plan(["old", "new"], {"new"}, {"old"}, repeat=100, heavy_repeat=7)
        self.assertEqual(len(custom), len(default))
        for original, configured in zip(default, custom, strict=True):
            self.assertEqual(
                (configured.group, configured.workload, configured.storage, configured.filename),
                (original.group, original.workload, original.storage, original.filename),
            )
            self.assertEqual(configured.repeat, 7 if configured.workload == "new" else 100)

    def test_default_full_cohort_still_has_312_cases(self) -> None:
        baseline = [f"old-{index}" for index in range(32)]
        workloads = baseline + [f"new-{index}" for index in range(4)]
        heavy = {baseline[0], baseline[1]}
        default = plan(workloads, heavy, set(baseline))
        self.assertEqual(len(default), 312)
        self.assertEqual(default, plan(workloads, heavy, set(baseline), repeat=10, heavy_repeat=3))

    def test_repeat_bounds_apply_to_cli_and_direct_planning(self) -> None:
        for count in (1, 1000):
            self.assertEqual(repeat_count(str(count)), count)
            self.assertTrue(all(case.repeat == count for case in plan(["x"], set(), repeat=count)))
            self.assertTrue(
                all(case.repeat == count for case in plan(["x"], {"x"}, heavy_repeat=count))
            )
        for count in (-1, 0, 1001):
            with self.assertRaises(argparse.ArgumentTypeError):
                repeat_count(str(count))
            with self.assertRaises(ValueError):
                plan(["x"], set(), repeat=count)
            with self.assertRaises(ValueError):
                plan(["x"], {"x"}, heavy_repeat=count)
        with self.assertRaises(argparse.ArgumentTypeError):
            repeat_count("1.5")

    @staticmethod
    def report(latency: float, work: str = "100") -> LabReport:
        return {
            "prepared_document_sample": {
                "median_ms": latency,
                "verdict": "Holds",
                "semantic": {"work": work, "states": "16", "named_edges": "64"},
            },
            "fresh_process_samples": [{"peak_rss_bytes": "4096"}],
        }

    def test_summary_keeps_raw_groups_and_rejects_semantic_mismatches(self) -> None:
        reports = {
            Case(group, "fixture", mode, 10): self.report(10 if mode == "generic" else 8)
            for group in range(3)
            for mode in ("generic", "auto")
        }
        summary = summarize(reports)
        self.assertFalse(summary["individual_class_promotion_established"])
        self.assertAlmostEqual(summary["rows"][0]["latency_improvement_fraction"], 0.2)
        self.assertEqual(summary["rows"][0]["modes"]["auto"]["group_medians_ms"], [8, 8, 8])
        reports[Case(1, "fixture", "auto", 10)] = self.report(8, "101")
        with self.assertRaisesRegex(ValueError, "semantic mismatch"):
            summarize(reports)


if __name__ == "__main__":
    unittest.main()

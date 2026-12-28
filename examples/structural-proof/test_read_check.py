"""Independent fixture tests for the migration guide's reader."""

from unittest import TestCase

from read_check import summarize

V1 = {
    "schema": "model-workbench/check/v1",
    "diagnostic": None,
    "request": {"instance": None},
    "result": {
        "verdict": "instance-found",
        "generation": "generic",
        "stats": {"work": "9007199254740993"},
    },
}
SAT_EVIDENCE = {
    "kind": "structural_sat",
    "basis": {"kind": "checked_contradiction", "phase": "target"},
    "work": {"budget": {"kind": "verified", "version": 1, "used": "18446744073709551615"}},
}
RESULT = {
    "verdict": "holds",
    "solver": {"requested": "auto", "selected": "owned", "reason": "supported_structural_query"},
    "evidence": SAT_EVIDENCE,
}
V2 = {"schema": "model-workbench/check/v2", "status": "checked", "request": {}, "result": RESULT}


class CheckReaderTests(TestCase):
    def test_legacy_spelling_and_large_decimal_remain_exact(self) -> None:
        report = summarize(V1)
        self.assertEqual(
            (report.verdict, report.solver, report.work),
            (
                "instance_found",
                "exhaustive",
                "9007199254740993",
            ),
        )

    def test_v2_reports_selected_solver_and_separate_evidence_basis(self) -> None:
        report = summarize(V2)
        self.assertEqual(
            (report.verdict, report.solver, report.evidence, report.work),
            (
                "holds",
                "owned",
                "checked_contradiction",
                "18446744073709551615",
            ),
        )

    def test_incomplete_and_unavailable_work_remain_distinct(self) -> None:
        cutoff = V2 | {
            "result": RESULT
            | {
                "verdict": "cutoff",
                "evidence": {
                    "kind": "structural_sat",
                    "basis": {"kind": "incomplete"},
                    "work": {"budget": {"kind": "verified", "used": "0"}},
                },
            },
        }
        no_instance = V2 | {
            "result": {
                "verdict": "no_admissible_configuration",
                "solver": {"selected": "exhaustive", "reason": "default"},
                "evidence": {"kind": "exhaustive_no_instance"},
            },
        }
        self.assertEqual((summarize(cutoff).verdict, summarize(cutoff).work), ("cutoff", "0"))
        self.assertIsNone(summarize(no_instance).work)

    def test_unknown_or_malformed_results_are_rejected(self) -> None:
        for report in (
            V2 | {"schema": "model-workbench/check/v3"},
            V2 | {"result": RESULT | {"verdict": "finished"}},
            V2 | {"status": "unexpected"},
            V2 | {"status": "error"},
            V2 | {"diagnostic": {"kind": "input"}},
            V2 | {"result": RESULT | {"evidence": {"kind": "unknown"}}},
            V2
            | {
                "result": RESULT
                | {
                    "evidence": SAT_EVIDENCE
                    | {"basis": {"kind": "checked_contradiction", "phase": "facts"}}
                },
            },
            V1 | {"result": {"verdict": "holds", "stats": {"work": 1}}},
            V1 | {"result": {"verdict": "holds", "stats": {"work": "18446744073709551616"}}},
        ):
            with self.subTest(report=report), self.assertRaises(ValueError):
                summarize(report)

    def test_pinned_scope_is_reported_and_removing_provenance_fails(self) -> None:
        configuration = {"scope": {"Worker": ["a"]}, "bindings": []}
        pinned_result = {
            "verdict": "holds",
            "expectation": None,
            "judgement": None,
            "instance": None,
            "selection": {"scope": configuration["scope"]},
            "solver": {
                "requested": "auto",
                "selected": "exhaustive",
                "reason": "pinned_configuration",
            },
            "evidence": {"kind": "exhaustive", "generation": "pinned", "stats": {"work": "329"}},
        }
        v2 = V2 | {"request": {"pinned": {"instance": configuration}}, "result": pinned_result}
        legacy_result: dict[str, object] = {
            "verdict": "holds",
            "generation": "pinned",
            "expectation": None,
            "judgement": None,
            "selection": {"scope": configuration["scope"]},
            "instance": None,
            "stats": {"work": "329"},
        }
        v1 = V1 | {
            "request": {"instance_requested": True, "instance": configuration},
            "result": legacy_result,
        }
        self.assertEqual(summarize(v1), summarize(v2))
        self.assertEqual(summarize(v2).coverage_scope, "pinned_configuration")
        self.assertEqual(summarize(V2).coverage_scope, "scenario")
        wrong_instance = {"scope": configuration["scope"], "bindings": [{"name": "extra"}]}
        stripped_v2 = v2 | {
            "request": {},
            "result": pinned_result
            | {
                "solver": {"selected": "exhaustive"},
                "evidence": {"kind": "exhaustive", "stats": {"work": "329"}},
            },
        }
        for broken in (
            stripped_v2,
            v1 | {"request": {}, "result": legacy_result | {"generation": None}},
            v2
            | {
                "request": {},
                "result": pinned_result
                | {
                    "solver": {"selected": "exhaustive", "reason": None},
                    "evidence": {
                        "kind": "exhaustive",
                        "generation": None,
                        "stats": {"work": "329"},
                    },
                },
            },
            v1 | {"result": legacy_result | {"selection": {"scope": {"Worker": ["b"]}}}},
            v2 | {"result": pinned_result | {"selection": {"scope": {"Worker": ["b"]}}}},
            v1 | {"result": legacy_result | {"instance": wrong_instance}},
            v2 | {"result": pinned_result | {"instance": wrong_instance}},
            v1 | {"request": {}},
            v2 | {"request": {}},
            v2 | {"request": {"pinned": {"instance": None}}},
            v2 | {"result": pinned_result | {"judgement": "met"}},
            v2
            | {
                "result": pinned_result
                | {"solver": {"selected": "exhaustive", "reason": "default"}}
            },
        ):
            with self.subTest(report=broken), self.assertRaises(ValueError):
                summarize(broken)

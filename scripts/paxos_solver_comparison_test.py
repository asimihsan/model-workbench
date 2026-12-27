"""Reject wrong or incomplete same-clause benchmark evidence."""

import hashlib
import json
import runpy
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch

TOOL = runpy.run_path(str(Path(__file__).resolve().parent / "forgejo/compare-paxos-clauses.py"))


class ComparisonEvidenceTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)
        self.output = self.folder / "stdout"
        self.formula = TOOL["Formula"](
            self.folder / "input.cnf",
            "a" * 64,
            "Safe",
            "NoDesign",
            "target",
            2,
            ((1,), (-2,)),
            "sat",
        )

    def test_cadical_requires_terminal_status_and_a_complete_assignment(self) -> None:
        self.output.write_text("s SATISFIABLE\nv 1\nv -2 0\n")
        self.assertEqual(TOOL["cadical_answer"](self.output, 10, self.formula), "sat")
        for invalid in (
            "s SATISFIABLE\nv 1 0\n",
            "s SATISFIABLE\nv 1 -1 0\n",
            "s SATISFIABLE\nv -1 -2 0\n",
            "s SATISFIABLE\nv 1 -2 0\ns UNKNOWN\n",
        ):
            self.output.write_text(invalid)
            with self.subTest(text=invalid), self.assertRaises(ValueError):
                TOOL["cadical_answer"](self.output, 10, self.formula)

    def test_owned_checks_work_budget_assignment_and_cutoff_consistency(self) -> None:
        receipt = {
            "backend": "learning",
            "verdict": "sat",
            "variables": 2,
            "clauses": 2,
            "work_limit": "10",
            "learning": {"learned_width_limit": 512, "cutoff": None},
            "assignment": [True, False],
            "search_work": {"work": 5},
            "wall_us": {"parse": "3", "solve": "1"},
        }
        self.output.write_text(json.dumps(receipt))
        self.assertEqual(TOOL["owned_answer"](self.output, 0, self.formula, 10)["verdict"], "sat")
        for mutation in (
            {"work_limit": "11"},
            {"assignment": [1, 0]},
            {"assignment": [True]},
            {"verdict": "unknown", "assignment": None},
            {
                "verdict": "unknown",
                "assignment": None,
                "learning": {"learned_width_limit": 512, "cutoff": "work"},
            },
        ):
            self.output.write_text(json.dumps(receipt | mutation))
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                TOOL["owned_answer"](self.output, 0, self.formula, 10)

    def test_artifact_digest_is_checked_before_claiming_a_scope(self) -> None:
        manifest = self.folder / "manifest.json"
        manifest.write_text("{}")
        with self.assertRaisesRegex(ValueError, "wrong clause manifest digest"):
            TOOL["read_inputs"](self.folder, "b" * 40, "c" * 64)

    def test_cutoff_counts_survive_separate_completion_statistics(self) -> None:
        rows = [
            {"verdict": "sat", "wall_seconds": 0.1, "cpu_seconds": 0.08, "peak_rss_kib": 512},
            {"verdict": "unknown", "wall_seconds": 1.0, "cpu_seconds": 0.9, "peak_rss_kib": 1024},
        ]
        summary = TOOL["summarize"](rows)
        self.assertEqual((summary["complete"], summary["incomplete"]), (1, 1))
        self.assertEqual(summary["wall_seconds"], {"median": 0.1, "p95": 0.1})

    def test_disjoint_successes_do_not_produce_paired_medians(self) -> None:
        done = {"verdict": "sat", "wall_seconds": 0.1, "cpu_seconds": 0.08, "peak_rss_kib": 512}
        cutoff = {"verdict": "unknown"}
        rows = {
            "owned": [{**done, "trial": 0}, {**cutoff, "trial": 1}],
            "cadical": [{**cutoff, "trial": 0}, {**done, "trial": 1}],
        }
        paired = TOOL["paired_summary"](rows)
        self.assertEqual(paired["trials"], [])
        self.assertNotIn("wall_seconds", paired["owned"])
        self.assertNotIn("wall_seconds", paired["cadical"])

    def test_proof_limits_are_reported_by_stage(self) -> None:
        args = SimpleNamespace(
            cadical=Path("/cadical"), drat_trim=Path("/drat-trim"), seconds=1, rss_kib=262144
        )
        measured = TOOL["MEASUREMENT"]
        measure = measured["Measurement"]
        good = measure(20, None, 0.1, 0.1, 0, 16, 16, 64)
        generation = measure(-9, "wall_cutoff", 1.1, 0.1, 0, 16, 16, 64)
        verification = measure(0, "rss_inconclusive", 0.1, 0.1, 0, 262145, 16, 64)
        with patch.dict(measured, run_process=lambda *_: generation):
            receipt = TOOL["certify"](args, self.formula, self.folder)
        self.assertEqual(
            (receipt["status"], receipt["stage"], receipt["reason"]),
            ("unverified", "generation", "wall_cutoff"),
        )

        def measure_check(
            command: list[Path | str], _: Path, stdout: Path, *rest: object
        ) -> object:
            del rest
            if command[0] == args.cadical:
                Path(command[-1]).write_text("0\n")
                stdout.write_text("s UNSATISFIABLE\n")
                return good
            stdout.write_text("s VERIFIED\n")
            return verification

        with patch.dict(measured, run_process=measure_check):
            receipt = TOOL["certify"](args, self.formula, self.folder)
        self.assertEqual(
            (receipt["status"], receipt["stage"], receipt["reason"]),
            ("unverified", "verification", "rss_inconclusive"),
        )

    def test_failed_certificate_keeps_the_timed_rows(self) -> None:
        args = SimpleNamespace(
            inputs=self.folder,
            output=self.folder / "report",
            revision="b" * 40,
            owned=self.formula.path,
            cadical=self.formula.path,
            drat_trim=self.formula.path,
            trials=1,
            seconds=1,
            rss_kib=262_144,
            work=10,
        )
        stub = b"fixture"
        args.owned.write_bytes(stub)
        (args.inputs / "manifest.json").write_bytes(stub)
        digest = hashlib.sha256(stub).hexdigest()
        args.owned_sha256 = args.cadical_sha256 = args.drat_trim_sha256 = args.manifest_sha256 = (
            digest
        )
        formula = TOOL["Formula"](
            args.owned, digest, "Safe", "NoDesign", "target", 1, ((1,), (-1,)), "unsat"
        )
        cutoff = {
            "verdict": "unknown",
            "limit": "wall_cutoff",
            "user_seconds": 0.1,
            "system_seconds": 0.0,
        }
        proof = {"status": "unverified", "stage": "generation", "reason": "wall_cutoff"}
        with (
            patch.dict(
                TOOL["compare"].__globals__,
                read_inputs=lambda *_: [formula],
                sample=lambda *_: cutoff,
                certify=lambda *_: proof,
            ),
            patch("subprocess.check_output", return_value="3.1.1\n"),
            patch("os.sched_getaffinity", return_value={0}, create=True),
            patch("os.sched_setaffinity", create=True),
            self.assertRaisesRegex(ValueError, "unverified UNSAT certificates"),
        ):
            TOOL["compare"](args)
        record = json.loads((args.output / "comparison.json").read_text())
        self.assertEqual(record["unsat_certificates"], [proof])
        self.assertEqual(record["formulas"][0]["paired_summary"]["trials"], [])
        self.assertEqual(record["formulas"][0]["samples"]["owned"][0]["limit"], "wall_cutoff")


if __name__ == "__main__":
    unittest.main()

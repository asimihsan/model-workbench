"""Check that the benchmark receipt binds paired clause files to the probe."""

import hashlib
import json
import re
import runpy
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

PROFILE = runpy.run_path(
    str(Path(__file__).resolve().parent / "forgejo/profile-flexible-paxos-phases.py")
)
FACTS = b"p cnf 1 1\n1 0\n"


class ClauseExportTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.probe = self.root / "probe"
        self.probe.write_bytes(b"reference probe")
        self.identities = {
            "probe_sha256": hashlib.sha256(self.probe.read_bytes()).hexdigest(),
            "source_sha256": PROFILE["digest"](PROFILE["STUDY"]["SOURCE"]),
            "cli_sha256": "a" * 64,
        }
        self.revision = "b" * 40
        self.references = {index: {"exit_code": int(index >= 3)} for index in range(6)}

    def test_records_exact_inputs_for_every_query_and_phase(self) -> None:
        def emit(command: list[Path | str], *, timeout: int) -> bytes:
            self.assertEqual(timeout, 60)
            if command[-1] == "facts":
                return FACTS
            absent = command[-2] == "NoDesign" or command[-3:-1] == ["Safe", "BadCrossPhase"]
            literal = b"-1" if absent else b"1"
            return b"p cnf 1 2\n1 0\n" + literal + b" 0\n"

        out = self.root / "dimacs"
        with patch.object(subprocess, "check_output", side_effect=emit):
            PROFILE["retain_clauses"](
                self.probe, out, self.revision, self.identities, self.references
            )
        receipt = json.loads((out / "manifest.json").read_bytes())
        self.assertEqual(receipt["engine_revision"], self.revision)
        self.assertEqual(receipt["probe_sha256"], self.identities["probe_sha256"])
        records = receipt["inputs"]
        self.assertEqual(len(records), 12)
        for index, (scenario, prop) in enumerate(PROFILE["STUDY"]["QUERIES"]):
            for offset, phase in enumerate(("facts", "target")):
                row = records[2 * index + offset]
                self.assertEqual(
                    (row["scenario"], row["property"], row["phase"]), (scenario, prop, phase)
                )
                self.assertEqual(row["file"], f"{index}-{phase}.cnf")
                self.assertEqual(
                    row["sha256"], hashlib.sha256((out / row["file"]).read_bytes()).hexdigest()
                )
                self.assertEqual(
                    row["expected"], "unsat" if phase == "target" and index >= 3 else "sat"
                )

    def test_capacity_receipts_distinguish_inconsistent_facts_and_unreachable_targets(self) -> None:
        comparator = runpy.run_path(
            str(Path(__file__).resolve().parent / "forgejo/compare-paxos-clauses.py")
        )
        source = PROFILE["CAPACITY_SOURCE"]
        identities = self.identities | {"source_sha256": PROFILE["digest"](source)}
        controls = PROFILE["capacity_controls"]()
        declarations = re.findall(
            r"^  (?:find instance|check) (\w+) in (\w+)",
            source.read_text(encoding="utf-8"),
            re.MULTILINE,
        )
        self.assertEqual(len(declarations), 8)
        self.assertEqual([(case.property, case.scenario) for case in controls], declarations)
        expected = {
            "BorrowAllowed": (("sat", "sat"), ("sat", "sat")),
            "LocalOnly": (("unsat", "unsat"), ("unsat", "unsat")),
            "EnoughCapacity": (("sat", "sat"), ("sat", "sat")),
            "AddCapacity": (("sat", "sat"), ("sat", "unsat")),
        }
        observed = {}
        for index in range(0, len(controls), 2):
            facts, invariant = controls[index : index + 2]
            self.assertEqual(invariant.property, "NoBorrowedWorker")
            self.assertEqual(invariant.scenario, facts.scenario)
            observed[facts.scenario] = (
                (facts.facts, facts.target),
                (invariant.facts, invariant.target),
            )
        self.assertEqual(observed, expected)

        out = self.root / "capacity"
        with patch.object(
            subprocess,
            "check_output",
            side_effect=([FACTS, b"p cnf 1 2\n1 0\n1 0\n"] * len(controls)),
        ) as emitted:
            PROFILE["export_clauses"](
                self.probe,
                out,
                self.revision,
                identities,
                source,
                PROFILE["CAPACITY_SCHEMA"],
                controls,
            )
        self.assertTrue(all(call.args[0][1] == source for call in emitted.call_args_list))
        path = out / "manifest.json"
        formulas = comparator["read_inputs"](out, self.revision, PROFILE["digest"](path))
        self.assertEqual(len(formulas), 16)
        self.assertEqual([entry.expected for entry in formulas].count("unsat"), 5)
        receipt = json.loads(path.read_bytes())
        receipt["inputs"][2]["expected"] = "unsat"
        path.write_text(json.dumps(receipt), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "expected scope"):
            comparator["read_inputs"](out, self.revision, PROFILE["digest"](path))

    def test_failover_controls_bind_inventory_and_proof_phase(self) -> None:
        comparator = runpy.run_path(
            str(Path(__file__).resolve().parent / "forgejo/compare-paxos-clauses.py")
        )
        source = PROFILE["FAILOVER_SOURCE"]
        controls = PROFILE["failover_controls"]()
        declarations = re.findall(
            r"^  (?:find instance|check) (\w+) in (\w+)",
            source.read_text(encoding="utf-8"),
            re.MULTILINE,
        )
        self.assertEqual([(case.property, case.scenario) for case in controls], declarations)
        self.assertEqual(len(controls), 8)
        destination = self.root / "failover"
        identities = self.identities | {"source_sha256": PROFILE["digest"](source)}
        with patch.object(
            subprocess,
            "check_output",
            side_effect=[FACTS, b"p cnf 1 2\n1 0\n1 0\n"] * len(controls),
        ) as emitted:
            PROFILE["export_clauses"](
                self.probe,
                destination,
                self.revision,
                identities,
                source,
                PROFILE["FAILOVER_SCHEMA"],
                controls,
            )
        self.assertEqual(
            [call.args[0] for call in emitted.call_args_list],
            [
                [self.probe, source, scenario, property_name, phase]
                for property_name, scenario in declarations
                for phase in ("facts", "target")
            ],
        )
        manifest = destination / "manifest.json"
        formulas = comparator["read_inputs"](
            destination, self.revision, PROFILE["digest"](manifest)
        )
        self.assertEqual(
            [(f.scenario, f.property, f.phase) for f in formulas if f.expected == "unsat"],
            [
                ("Normal", "NoStandby", "target"),
                ("Outage", "LocalPlan", "target"),
                ("LocalOnly", "Feasible", "facts"),
                ("LocalOnly", "Feasible", "target"),
                ("Rezone", "NoStandby", "target"),
            ],
        )
        receipt = json.loads(manifest.read_bytes())
        receipt["inputs"][10]["expected"] = "sat"
        manifest.write_text(json.dumps(receipt), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "expected scope"):
            comparator["read_inputs"](destination, self.revision, PROFILE["digest"](manifest))

    def test_rejects_cutoff_target_or_modified_facts_without_a_manifest(self) -> None:
        for ordinal, target in enumerate(
            (
                FACTS,
                b"p cnf 1 2\n-1 0\n1 0\n",
                b"p cnf 1 2\n1 0\n2 0\n",
            )
        ):
            with self.subTest(target=target):
                out = self.root / f"invalid-{ordinal}"
                with (
                    patch.object(subprocess, "check_output", side_effect=[FACTS, target]),
                    self.assertRaisesRegex(ValueError, "target|out-of-range"),
                ):
                    PROFILE["retain_clauses"](
                        self.probe,
                        out,
                        self.revision,
                        self.identities,
                        self.references,
                    )
                self.assertFalse((out / "manifest.json").exists())

    def test_rejects_invalid_clause_even_when_both_formulas_share_it(self) -> None:
        for ordinal, invalid in enumerate((b"2 0", b"1 0 0", b"1")):
            with self.subTest(invalid=invalid):
                out = self.root / f"invalid-facts-{ordinal}"
                facts = b"p cnf 1 1\n" + invalid + b"\n"
                target = b"p cnf 1 2\n" + invalid + b"\n1 0\n"
                with (
                    patch.object(subprocess, "check_output", side_effect=[facts, target]),
                    self.assertRaisesRegex(ValueError, "terminal zero|out-of-range"),
                ):
                    PROFILE["retain_clauses"](
                        self.probe,
                        out,
                        self.revision,
                        self.identities,
                        self.references,
                    )
                self.assertFalse((out / "manifest.json").exists())


if __name__ == "__main__":
    unittest.main()

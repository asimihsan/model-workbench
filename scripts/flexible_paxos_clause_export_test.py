"""Check that the benchmark receipt binds paired clause files to the probe."""

import hashlib
import json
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

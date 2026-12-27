import subprocess
import tempfile
import unittest
from pathlib import Path
from runpy import run_path
from unittest.mock import patch

PROOF = run_path(str(Path(__file__).with_name("forgejo") / "check-structural-proofs.py"))


class ProofEvidenceTests(unittest.TestCase):
    def verify_target(self, work: object, scope: object, grants: dict[str, object]) -> None:
        proof_sha = "a" * 64
        source_sha = "b" * 64
        case = PROOF["ProofCase"]("publishing", "target", 0, "checked_target_proof")
        checked = {
            "evidence_basis": case.evidence_basis,
            "outcome": "holds",
            "proof": {
                "status": "saved",
                "phase": "target",
                "checker": {"used": work},
                "sha256": proof_sha,
            },
            "source_sha256": source_sha,
            "instance": {"scope": scope, "bindings": [{"name": "grants", "value": grants}]},
        }
        replay = {
            "status": "verified",
            "phase": "target",
            "work": work,
            "proof_sha256": proof_sha,
            "source_sha256": source_sha,
        }
        PROOF["verify_evidence"](case, checked, replay, proof_sha, source_sha)

    def test_work_must_be_one_canonical_decimal_u64(self) -> None:
        scope = {"Team": ["News"]}
        grants: dict[str, object] = {"kind": "set", "value": []}
        self.verify_target("0", scope, grants)
        self.verify_target(str(2**64 - 1), scope, grants)
        for work in (None, True, "-1", "01", str(2**64)):
            with self.subTest(work=work), self.assertRaisesRegex(SystemExit, "work verification"):
                self.verify_target(work, scope, grants)

    def test_target_receipt_needs_a_scope_and_set_contents(self) -> None:
        with self.assertRaisesRegex(SystemExit, "legal typed configuration"):
            self.verify_target("7", None, {"kind": "set", "value": []})
        with self.assertRaisesRegex(SystemExit, "legal typed configuration"):
            self.verify_target("7", {"Team": ["News"]}, {"kind": "set"})

    def test_retains_exact_cli_response_and_accepts_an_object(self) -> None:
        response = b'{"status":"verified"}\n'
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            destination = root / "replay.json"
            with patch.object(
                subprocess, "run", return_value=subprocess.CompletedProcess([], 0, response, b"")
            ):
                result = PROOF["run_json"](Path("workbench"), root, destination, 0, "replay-proof")
            self.assertEqual(result, {"status": "verified"})
            self.assertEqual(destination.read_bytes(), response)

    def test_rejects_a_non_object_even_after_a_successful_cli_exit(self) -> None:
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            destination = root / "replay.json"
            with (
                patch.object(
                    subprocess, "run", return_value=subprocess.CompletedProcess([], 0, b"[]", b"")
                ),
                self.assertRaisesRegex(TypeError, "Expected an evidence object"),
            ):
                PROOF["run_json"](Path("workbench"), root, destination, 0, "replay-proof")
            self.assertEqual(destination.read_bytes(), b"[]")

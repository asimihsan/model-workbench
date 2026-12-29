"""Regression controls for completing an Order Delivery evidence directory."""

import hashlib
import json
import tempfile
import unittest
from pathlib import Path

from order_delivery_review_evidence import cli_identity, seal


class OrderDeliveryEvidenceTest(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.cli = root / "workbench"
        self.cli.write_text("#!/bin/sh\nprintf 'model-workbench test-version\\n'\n")
        self.cli.chmod(0o700)
        self.identity = cli_identity(str(self.cli))
        self.directory = root / "evidence"
        (self.directory / "scheduled").mkdir(parents=True)
        self.source = b"model OrderDelivery\n"
        self.files = {
            "order_delivery.model": self.source,
            "revision.txt": b"checkout-revision\n",
            "queued.trace.json": self.trace("BestEffort"),
            "queued.mmd": b"queued diagram\n",
            "contrast.txt": (
                "baseline publication=saved name=01-baseline.trace.json "
                f"sha256={hashlib.sha256(self.trace('BestEffort')).hexdigest()}\n"
                "alternative publication=saved name=02-alternative.trace.json "
                f"sha256={hashlib.sha256(self.trace('ScheduledRetry')).hexdigest()}\n"
            ).encode(),
            "scheduled/01-baseline.trace.json": self.trace("BestEffort"),
            "scheduled/02-alternative.trace.json": self.trace("ScheduledRetry"),
            "forgotten.mmd": b"forgotten diagram\n",
            "never-forget.txt": b"independent check\n",
        }
        for name, data in self.files.items():
            (self.directory / name).write_bytes(data)
        self.manifest = self.directory / "SHA256SUMS"

    def trace(self, scenario: str) -> bytes:
        return json.dumps(
            {
                "payload": {
                    "model": "OrderDelivery",
                    "property": "DeliveredAfterAcceptance",
                    "scenario": scenario,
                    "source_sha256": hashlib.sha256(self.source).hexdigest(),
                }
            }
        ).encode()

    def complete(self) -> None:
        seal(self.directory, str(self.cli), self.identity)

    def test_manifest_covers_every_exported_file(self) -> None:
        self.complete()
        binary = hashlib.sha256(self.cli.read_bytes()).hexdigest()
        self.files["workbench-cli.txt"] = (
            f"model-workbench test-version\nExecutable SHA-256 {binary}\n".encode()
        )
        expected = {
            f"{hashlib.sha256(data).hexdigest()}  {name}" for name, data in self.files.items()
        }
        lines = self.manifest.read_text().splitlines()
        self.assertCountEqual(lines, expected)
        self.assertEqual(
            (self.directory / "workbench-cli.txt").read_bytes(), self.files["workbench-cli.txt"]
        )

    def test_changed_model_cannot_complete(self) -> None:
        (self.directory / "order_delivery.model").write_bytes(self.source + b"\n")
        with self.assertRaisesRegex(ValueError, "Trace selection or source differs"):
            self.complete()
        self.assertFalse(self.manifest.exists())

    def test_baseline_in_alternative_slot_cannot_complete(self) -> None:
        (self.directory / "scheduled/02-alternative.trace.json").write_bytes(
            self.trace("BestEffort")
        )
        with self.assertRaisesRegex(ValueError, "02-alternative"):
            self.complete()
        self.assertFalse(self.manifest.exists())

    def test_changed_executable_cannot_complete(self) -> None:
        self.cli.write_bytes(self.cli.read_bytes() + b"# changed without a version bump\n")
        with self.assertRaisesRegex(ValueError, "executable changed"):
            self.complete()
        self.assertFalse(self.manifest.exists())

    def test_missing_report_cannot_complete(self) -> None:
        (self.directory / "never-forget.txt").unlink()
        with self.assertRaises(FileNotFoundError):
            self.complete()
        self.assertFalse(self.manifest.exists())

    def test_modified_trace_with_same_selection_cannot_complete(self) -> None:
        path = self.directory / "scheduled/02-alternative.trace.json"
        path.write_bytes(path.read_bytes() + b"\n")
        with self.assertRaisesRegex(ValueError, "Contrast receipt differs"):
            self.complete()
        self.assertFalse(self.manifest.exists())

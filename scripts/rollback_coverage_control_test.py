"""Verify the checked-in Rollback tutorial's isolated fault preparation."""

import hashlib
import json
from pathlib import Path
from runpy import run_path
from tempfile import TemporaryDirectory
from unittest import TestCase

CONTROL = run_path(
    str(Path(__file__).resolve().parents[1] / "examples/rollback/coverage_control.py")
)


class RollbackCoverageControlTests(TestCase):
    def test_fault_changes_only_delivery_and_rebinds_the_probe(self) -> None:
        with TemporaryDirectory() as temp:
            model, manifest = CONTROL["prepare_fault"](Path(temp) / "blocked")
            source = model.read_bytes()
            original = CONTROL["MODEL"].read_bytes()
            self.assertEqual(
                source.replace(b"when false and queueCanTake(", b"when queueCanTake(", 1),
                original,
            )
            [row] = json.loads(manifest.read_text())["probes"]
            probe = row["probe"]
            self.assertEqual(probe["source_sha256"], hashlib.sha256(source).hexdigest())
            self.assertEqual(source[probe["start"] : probe["end"]], CONTROL["SITE"])
            self.assertEqual(row["expect"]["arms"], [0, 1])

    def test_fault_does_not_overwrite_existing_files(self) -> None:
        with TemporaryDirectory() as temp:
            output = Path(temp)
            existing = output / "blocked.model"
            existing.write_bytes(b"before")
            with self.assertRaises(FileExistsError):
                CONTROL["prepare_fault"](output)
            self.assertEqual(existing.read_bytes(), b"before")

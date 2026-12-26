"""Check the baseline policy without depending on a global Vale installation."""

import io
import tempfile
import unittest
from collections import Counter
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

import check_prose as prose

DOCUMENT = "guide.md"
SOURCE = "Start here in order to configure the checker."


def suggestion(line: int) -> prose.Alert:
    return {
        "Check": "Personal.Wordiness",
        "Line": line,
        "Message": "Consider 'to' instead of 'in order to'.",
        "Severity": "suggestion",
        "Span": [12, 22],
    }


class BaselineTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = self.enterContext(tempfile.TemporaryDirectory())
        self.root = Path(directory)
        self.document = self.root / DOCUMENT
        self.document.write_text(SOURCE + "\n", encoding="utf-8")
        self.baseline_file = self.root / prose.BASELINE
        self.baseline_file.parent.mkdir()
        self.baseline_file.write_text("[]\n", encoding="utf-8")
        self.enterContext(patch.object(prose, "ROOT", self.root))
        self.enterContext(patch.object(prose, "documents", return_value=[DOCUMENT]))

    def fingerprint(self, line: int) -> prose.Fingerprint:
        return prose.locate(
            DOCUMENT, self.document.read_text(encoding="utf-8").splitlines(), [suggestion(line)]
        )[0].key

    def run_check(
        self,
        alerts: list[prose.Alert],
        previous: Counter[prose.Fingerprint],
        *,
        inventory: bool = False,
        prune: bool = False,
    ) -> tuple[int, str]:
        output = io.StringIO()
        with (
            patch.object(prose, "lint", return_value={DOCUMENT: alerts}),
            patch.object(prose, "committed_baseline", return_value=previous),
            redirect_stdout(output),
        ):
            status = prose.check(inventory, prune, "HEAD")
        return status, output.getvalue()

    def test_new_suggestion_fails_the_gate_and_inventory(self) -> None:
        for inventory in (False, True):
            status, output = self.run_check([suggestion(1)], Counter(), inventory=inventory)
            self.assertEqual(status, 1)
            self.assertIn("new suggestion [Personal.Wordiness]", output)
            self.assertIn("(0 tracked, 1 new)", output)

    def test_shifted_finding_keeps_its_fingerprint_and_inventory_is_reproducible(self) -> None:
        baseline = Counter([self.fingerprint(1)])
        self.baseline_file.write_text(prose.serialize_baseline(baseline), encoding="utf-8")
        self.document.write_text(f"# Heading\n\n{SOURCE}\n", encoding="utf-8")
        status, output = self.run_check([suggestion(3)], baseline, inventory=True)
        self.assertEqual(status, 0)
        self.assertIn("guide.md:3:12-22: tracked suggestion", output)
        self.assertEqual(
            self.run_check([suggestion(3)], baseline, inventory=True), (status, output)
        )

    def test_resolved_finding_requires_pruning(self) -> None:
        baseline = Counter([self.fingerprint(1)])
        self.baseline_file.write_text(prose.serialize_baseline(baseline), encoding="utf-8")
        self.document.write_text("Start here to configure the checker.\n", encoding="utf-8")
        status, output = self.run_check([], baseline)
        self.assertEqual(status, 1)
        self.assertIn("site:lint -- --prune", output)
        status, output = self.run_check([], baseline, prune=True)
        self.assertEqual(status, 0)
        self.assertIn("Removed 1 from the baseline", output)
        self.assertEqual(self.baseline_file.read_text(encoding="utf-8"), "[]\n")
        self.assertEqual(self.run_check([], baseline)[0], 0)

    def test_existing_fingerprint_cannot_hide_a_duplicate_or_baseline_growth(self) -> None:
        key = self.fingerprint(1)
        baseline = Counter({key: 1})
        self.baseline_file.write_text(prose.serialize_baseline(baseline), encoding="utf-8")
        status, output = self.run_check([suggestion(1), suggestion(1)], baseline)
        self.assertEqual(status, 1)
        self.assertIn("(1 tracked, 1 new)", output)

        grown = prose.serialize_baseline(Counter({key: 2}))
        self.baseline_file.write_text(grown, encoding="utf-8")
        status, output = self.run_check([suggestion(1), suggestion(1)], baseline, prune=True)
        self.assertEqual(status, 1)
        self.assertIn("Baseline addition", output)
        self.assertEqual(self.baseline_file.read_text(encoding="utf-8"), grown)


if __name__ == "__main__":
    unittest.main()

import unittest
from pathlib import Path
from typing import Any

import yaml
from forgejo.artifact_budget import possible_uploads, verify_budget

COMBINED_REF = "refs/heads/validation/roadmap/authorization-reduced-workers"


class ArtifactBudgetTests(unittest.TestCase):
    def setUp(self) -> None:
        workflow = Path(__file__).resolve().parents[1] / ".forgejo/workflows/ci.yml"
        self.workflow: dict[str, Any] = yaml.load(
            workflow.read_text(encoding="utf-8"), Loader=yaml.BaseLoader
        )
        self.steps: list[dict[str, Any]] = self.workflow["jobs"]["verify"]["steps"]

    def test_current_main_and_combined_counts_include_profile(self) -> None:
        self.assertEqual(verify_budget(self.workflow, "refs/heads/main"), 13)
        self.assertEqual(verify_budget(self.workflow, COMBINED_REF), 16)
        uploads = possible_uploads(self.workflow, COMBINED_REF)
        self.assertEqual(sum(upload.startswith("verify/profile:") for upload in uploads), 3)
        self.assertTrue(any("tlc-comparisons-" in upload for upload in uploads))
        self.assertFalse(any("two-phase-tlc-" in upload for upload in uploads))

    def test_seventeenth_artifact_is_rejected(self) -> None:
        self.steps.append(
            {
                "if": "matrix.lane == 'profile'",
                "uses": "actions/upload-artifact@v3",
                "with": {"name": "extra-profile-evidence"},
            }
        )
        with self.assertRaisesRegex(ValueError, "can upload 17 artifacts"):
            verify_budget(self.workflow, COMBINED_REF)

    def test_forgejo_upload_action_counts_toward_the_same_budget(self) -> None:
        self.steps.append(
            {
                "if": "matrix.lane == 'checks'",
                "uses": "https://code.forgejo.org/forgejo/upload-artifact@v4",
                "with": {"name": "forgejo-evidence"},
            }
        )
        with self.assertRaisesRegex(ValueError, "can upload 17 artifacts"):
            verify_budget(self.workflow, COMBINED_REF)

    def test_count_follows_producer_when_its_conditions_change(self) -> None:
        profile = next(step for step in self.steps if step.get("id") == "authorization_profile")
        profile["if"] = "matrix.lane == 'profile'"
        with self.assertRaisesRegex(ValueError, "can upload 17 artifacts"):
            verify_budget(self.workflow, COMBINED_REF)

    def test_unknown_producer_is_rejected(self) -> None:
        self.steps.append(
            {
                "if": "steps.misspelled.outputs.receipt != ''",
                "uses": "actions/upload-artifact@v3",
                "with": {"name": "unknown-receipt"},
            }
        )
        with self.assertRaisesRegex(ValueError, "unknown or later producer"):
            verify_budget(self.workflow, COMBINED_REF)

    def test_unknown_matrix_and_condition_are_rejected(self) -> None:
        step = {
            "if": "contains(github.ref, 'validation')",
            "uses": "actions/upload-artifact@v3",
            "with": {"name": "new-workflow-expression"},
        }
        self.steps.append(step)
        with self.assertRaisesRegex(ValueError, "unsupported condition"):
            verify_budget(self.workflow, COMBINED_REF)
        self.steps.pop()
        self.workflow["jobs"]["verify"]["strategy"]["matrix"]["host"] = ["native", "vm"]
        with self.assertRaisesRegex(ValueError, "unsupported matrix"):
            verify_budget(self.workflow, COMBINED_REF)

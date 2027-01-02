"""Exercise validation boundaries without compiling or invoking a proof solver."""

import json
import tempfile
import unittest
from copy import deepcopy
from pathlib import Path

from check_workspace import Metadata, validate
from mutate_production import mutate
from teaching import NOTES, annotated_source
from tutorial_cases import CASES, RollbackExercise, render

ROOT = Path(__file__).resolve().parents[1]


class ToolingTests(unittest.TestCase):
    def metadata(self) -> Metadata:
        edges = {
            "model-workbench-core": ["constraint-solver-finite-search"],
            "model-workbench-syntax": [],
            "model-workbench-protocol": ["serde", "serde_json", "schemars"],
            "model-workbench": [
                "model-workbench-core",
                "model-workbench-syntax",
                "model-workbench-protocol",
            ],
            "model-workbench-cli": ["model-workbench", "model-workbench-protocol"],
            "model-workbench-wasm": ["model-workbench"],
            "model-workbench-lab": ["model-workbench"],
            "model-workbench-conformance": [],
            "model-workbench-mcp": ["model-workbench", "model-workbench-protocol"],
            "model-workbench-web": ["leptos", "model-workbench-protocol"],
        }
        return {
            "packages": [
                {"name": name, "dependencies": [{"name": dep, "kind": None} for dep in deps]}
                for name, deps in edges.items()
            ]
        }

    def test_workspace_rejects_members_edges_and_extra_core_dependency(self) -> None:
        metadata = self.metadata()
        validate(metadata)
        metadata["packages"][0]["dependencies"].append({"name": "dev-helper", "kind": "dev"})
        validate(metadata)
        for fault in ("member", "edge", "core"):
            broken = deepcopy(metadata)
            if fault == "member":
                broken["packages"].pop()
            elif fault == "edge":
                broken["packages"][-1]["dependencies"].append(
                    {"name": "model-workbench", "kind": None}
                )
            else:
                broken["packages"][0]["dependencies"].append({"name": "extra", "kind": None})
            with self.subTest(fault=fault), self.assertRaises(ValueError):
                validate(broken)

    def test_conformance_toolkit_remains_engine_free(self) -> None:
        metadata = self.metadata()
        toolkit = next(
            p for p in metadata["packages"] if p["name"] == "model-workbench-conformance"
        )
        toolkit["dependencies"].append({"name": "proptest", "kind": "dev"})
        validate(metadata)
        toolkit["dependencies"][0]["kind"] = None
        with self.assertRaisesRegex(ValueError, "unexpected conformance dependencies"):
            validate(metadata)

    def test_mutation_requires_unique_anchor_and_preserves_source(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "source.rs"
            mutant = Path(directory) / "mutant.rs"
            source.write_text("work >= maximum\n")
            mutate(source, mutant, "work >= maximum", "work > maximum")
            self.assertEqual(mutant.read_text(), "work > maximum\n")
            self.assertEqual(source.read_text(), "work >= maximum\n")
            for body in ("missing", "work >= maximum; work >= maximum"):
                source.write_text(body)
                with self.assertRaisesRegex(ValueError, "exactly one production branch"):
                    mutate(source, mutant, "work >= maximum", "work > maximum")

    def test_rollback_selection_and_trace_stay_together(self) -> None:
        lesson = RollbackExercise(
            "test.model", "Old", "Repaired", "Safe", "Done", 17, "example.json"
        )
        original, replay, contrast, safety, completion = lesson.native()
        path = "{artifacts}/example.json"
        for step in (original, replay, contrast, safety, completion):
            self.assertEqual(step.args[1], "test.model")
            self.assertEqual(step.args[step.args.index("--work-limit") + 1], "17")
        self.assertEqual(original.args[2:6], ("--scenario", "Old", "--property", "Safe"))
        self.assertEqual(original.args[-2:], ("--trace", path))
        self.assertEqual(replay.args[2], path)
        self.assertEqual(
            contrast.args[4:-2],
            (
                "--property",
                "Safe",
                "--baseline",
                "Old",
                "--alternative",
                "Repaired",
                "--baseline-trace",
                path,
            ),
        )
        self.assertEqual(safety.args[2:6], ("--scenario", "Repaired", "--property", "Safe"))
        self.assertEqual(completion.args[2:6], ("--scenario", "Repaired", "--property", "Done"))

    def test_teaching_anchors_and_tutorial_case_contract(self) -> None:
        catalog = json.loads((ROOT / "examples/catalog.json").read_text())
        for identifier in NOTES:
            source = ROOT / next(e["source"] for e in catalog["examples"] if e["id"] == identifier)
            original = source.read_bytes()
            self.assertIn("//", annotated_source(ROOT, identifier))
            self.assertEqual(source.read_bytes(), original)
        self.assertEqual(
            set(CASES),
            {
                "startup",
                "rollback",
                "fencing",
                "two-phase-commit",
                "workshop-claims",
                "durable-inbox",
                "ben-or-faults",
                "ben-or-thresholds",
                "ben-or-two-rounds",
            },
        )
        for name, cases in CASES.items():
            commands = render(name)
            self.assertEqual(commands.count("target/release/model-workbench "), len(cases))
            self.assertNotIn("{artifacts}", commands)
            violations = [step.exit_code for step in cases if step.verdict == "violation"]
            if name == "workshop-claims":
                self.assertEqual(violations, [0, 0, 0])
                self.assertTrue(all(step.exit_code == 0 for step in cases))
            elif name.startswith("ben-or-"):
                count = 4 if name == "ben-or-two-rounds" else 1
                self.assertEqual(violations, [0] * count)
                self.assertEqual(
                    [step.args[0] for step in cases if step.exit_code != 0],
                    ["sensitivity"] if name == "ben-or-thresholds" else [],
                )
                self.assertTrue(
                    all(
                        step.stdout_markers
                        for step in cases
                        if step.args[0] in {"contrast", "sensitivity"}
                    )
                )
            else:
                self.assertIn(1, violations)
            self.assertTrue(any(step.verdict == "valid-replay" for step in cases))


if __name__ == "__main__":
    unittest.main()

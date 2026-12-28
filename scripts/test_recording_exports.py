"""Boundary controls for exporting independent implementation recordings."""

import json
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

from export_recordings import run, validate_engine
from recording_exports import inbox, replay_identity
from recording_exports.contract import Export, load


class RecordingExportTests(TestCase):
    def test_inbox_observation_rejects_a_foreign_identity_and_boolean_count(self) -> None:
        observation = {
            "phase": "Restarted",
            "markers": ["Second"],
            "application_rows": {"Second": 3},
        }
        counts = inbox.observed(observation)[2]["value"]["value"]
        self.assertEqual([entry[1]["value"]["name"] for entry in counts], ["Never", "Repeated"])
        for changed in (
            observation | {"application_rows": {"Second": True}},
            observation | {"application_rows": {"Third": 1}},
            observation | {"markers": ["Second", "Second"]},
        ):
            with (
                self.subTest(changed=changed),
                self.assertRaisesRegex(ValueError, "invalid observed"),
            ):
                inbox.observed(changed)

    def test_inbox_does_not_invent_a_missing_delivery_reply(self) -> None:
        call = {"name": "deliver", "request": "Second"}
        checkpoint = {
            "command": call,
            "observed": {
                "phase": "Running",
                "markers": [],
                "application_rows": {"Second": 1},
                "reply": None,
            },
        }
        raw = {"schedule": [call], "checkpoints": [checkpoint]}
        self.assertIsNone(inbox.steps(raw)[0]["reply"])
        with self.assertRaisesRegex(ValueError, "does not match"):
            inbox.steps(raw | {"schedule": [{"name": "deliver", "request": "First"}]})

    def test_replay_selects_confirmation_by_both_input_coordinates(self) -> None:
        mapping = replay_identity.observation_mapping()
        confirm = next(row for row in mapping["commands"] if row["command"] == "confirm")
        self.assertEqual(confirm["parameters"], ["generation", "position"])
        self.assertEqual(
            [
                (rule["action"], [value["value"]["value"]["name"] for value in rule["when"]])
                for rule in confirm["alternatives"]
            ],
            [
                ("receiveOriginalAck", ["Original", "Second"]),
                ("confirmFirst", ["Renewed", "First"]),
                ("confirmSecond", ["Renewed", "Second"]),
            ],
        )
        step = {
            "command": ["confirm", 0, 2],
            "reply": ["ack", "rejected"],
            "durable": {"generation": "Renewed", "cursor": "Empty", "reset": "Accepted"},
        }
        self.assertEqual(replay_identity.sample(step)["reply"], "ack:rejected")
        with self.assertRaisesRegex(ValueError, "unmapped"):
            replay_identity.sample(step | {"command": ["confirm", False, 2]})

    def test_recovery_rejects_a_reused_restart_pid(self) -> None:
        recording = {
            "initial_pid": 10,
            "steps": [{"command": ["restart"], "pid": 10, "exitcode": None}],
        }
        with self.assertRaisesRegex(ValueError, "process evidence"):
            replay_identity.verify_physical_steps(recording)

    def test_export_binds_the_exact_engine_revision(self) -> None:
        source_digest = "a" * 64
        simulated = subprocess.CompletedProcess(
            ["model-workbench"],
            0,
            stdout=json.dumps(
                {
                    "engine": {"revision": "wrong"},
                    "source_sha256": source_digest,
                    "result": {
                        "selection": {"scenario": "Safe", "property": "Valid"},
                        "verdict": "holds",
                    },
                }
            ).encode(),
        )
        with (
            patch("export_recordings.subprocess.run", return_value=simulated),
            self.assertRaisesRegex(ValueError, "exact model checkout"),
        ):
            validate_engine(
                Path("model-workbench"),
                Path("test.model"),
                "Safe",
                "Valid",
                "expected",
                source_digest,
            )

    def test_capture_reader_rejects_duplicate_object_keys(self) -> None:
        with TemporaryDirectory() as directory:
            capture = Path(directory) / "capture.json"
            capture.write_text('{"status":"matched","status":"unresolved"}')
            with self.assertRaisesRegex(ValueError, "duplicate capture"):
                load(capture)

    def test_inbox_uses_holding_engine_probe_and_preserves_previous_exports(self) -> None:
        source = "model snapshot"
        fixtures = [
            Export("split", {"scenario": "Split", "property": "AtMostOnce"}, "matched", 5, "split"),
            Export(
                "atomic", {"scenario": "Safe", "property": "AtMostOnce"}, "matched", 7, "durable"
            ),
        ]
        with TemporaryDirectory() as directory:
            root = Path(directory)
            model = root / "model"
            model.write_text(source)
            capture = root / "raw.json"
            capture.write_text("{}")
            output = root / "normalized"
            with (
                patch("export_recordings.inbox.exports", return_value=({}, fixtures)),
                patch(
                    "export_recordings.validate_engine", return_value={"revision": "rev"}
                ) as engine,
                patch("export_recordings.verify", return_value=b"{}\n"),
            ):
                run("inbox", model, capture, "rev", output, Path("model-workbench"))
                engine.assert_called_once()
                self.assertEqual(engine.call_args.args[2:4], ("Safe", "AtMostOnce"))
                before = (output / "manifest.json").read_bytes()
                with self.assertRaises(FileExistsError):
                    run("inbox", model, capture, "rev", output, None)
                self.assertEqual((output / "manifest.json").read_bytes(), before)

    def test_inbox_physical_checks_reject_a_reused_pid(self) -> None:
        recording = {
            "initial_pid": 10,
            "checkpoints": [
                {
                    "command": {"name": "crash"},
                    "pid": 10,
                    "generation": 1,
                    "exit_code": -9,
                    "observed": {"phase": "Down"},
                },
                {
                    "command": {"name": "recover"},
                    "pid": 10,
                    "generation": 2,
                    "exit_code": None,
                    "observed": {"phase": "Restarted"},
                },
            ],
        }
        with self.assertRaisesRegex(ValueError, "process evidence"):
            inbox.verify_process(recording)

    def test_engine_probe_reads_the_selection_inside_the_legacy_result(self) -> None:
        engine = {"revision": "expected", "version": "test"}
        source_digest = "a" * 64
        simulated = subprocess.CompletedProcess(
            ["model-workbench"],
            0,
            stdout=json.dumps(
                {
                    "engine": engine,
                    "source_sha256": source_digest,
                    "result": {
                        "selection": {"scenario": "Safe", "property": "AtMostOnce"},
                        "verdict": "holds",
                    },
                }
            ).encode(),
        )
        with patch("export_recordings.subprocess.run", return_value=simulated):
            self.assertEqual(
                validate_engine(
                    Path("model-workbench"),
                    Path("test.model"),
                    "Safe",
                    "AtMostOnce",
                    "expected",
                    source_digest,
                ),
                engine,
            )

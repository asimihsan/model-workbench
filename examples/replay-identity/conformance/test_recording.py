"""Check real recorded input and output against the independent fixture schedule."""

import os
import subprocess
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

from recording import Finding, Identity, Recording, Sample, capture, verify
from replay_conformance import UnresolvedRecording, main, observed_storage
from replay_records import StoredState
from schedule import BOUND, project
from test_schedule import witness_for


class RecordingExitTest(unittest.TestCase):
    def test_incomplete_capture_and_deadlines_report_unresolved(self) -> None:
        argv = [
            "run.py",
            "--workbench",
            __file__,
            "--revision",
            "revision",
            "--output",
            "capture",
        ]
        for error in [
            UnresolvedRecording("missing observation"),
            TimeoutError("receiver did not reach its barrier"),
            subprocess.TimeoutExpired("model-workbench", 60),
        ]:
            with (
                self.subTest(error=error),
                patch("sys.argv", argv),
                patch("sys.stderr"),
                patch("replay_conformance.compare", side_effect=error),
            ):
                self.assertEqual(main(), 3)

    def test_semantic_failure_remains_distinct(self) -> None:
        argv = [
            "run.py",
            "--workbench",
            __file__,
            "--revision",
            "revision",
            "--output",
            "capture",
        ]
        with (
            patch("sys.argv", argv),
            patch("replay_conformance.compare", side_effect=ValueError("mismatch")),
            self.assertRaisesRegex(ValueError, "mismatch"),
        ):
            main()


@unittest.skipUnless(os.name == "posix", "requires SIGKILL")
class RecordedExecutionTest(unittest.TestCase):
    recording: Recording

    @classmethod
    def setUpClass(cls) -> None:
        identity = Identity("engine", "source", "Bound", "DeliveredAfterStale", "trace")
        with tempfile.TemporaryDirectory() as directory:
            cls.recording = capture(Path(directory) / "recorded.sqlite", identity, observed_storage)

    def audit(self, recording: Recording) -> Finding:
        return verify(recording, self.recording.identity, project(witness_for(BOUND), BOUND))

    def replace_step(self, position: int, sample: Sample) -> Recording:
        steps = list(self.recording.steps)
        steps[position - 1] = sample
        return replace(self.recording, steps=tuple(steps))

    def test_real_recording_matches_recovery(self) -> None:
        self.assertEqual(self.audit(self.recording), Finding("matched", 11))

    def test_wrong_input_with_unchanged_cursor_is_detected(self) -> None:
        stale_ack = self.recording.steps[7]
        for command in (("confirm", 0, 1), ("confirm", 1, 1), ("confirm", False, 2)):
            with self.subTest(command=command):
                recording = self.replace_step(8, replace(stale_ack, command=command))
                result = "unresolved" if command[1] is False else "mismatch"
                self.assertEqual(self.audit(recording), Finding(result, 8, "command"))

    def test_durable_mismatch_precedes_a_later_missing_step(self) -> None:
        checkpoint = self.recording.steps[7]
        durable = checkpoint.durable
        assert durable is not None
        invalid = replace(checkpoint, durable={**durable, "cursor": "Second"})
        recording = self.replace_step(8, invalid)
        self.assertEqual(
            self.audit(replace(recording, steps=recording.steps[:9])),
            Finding("mismatch", 8, "cursor"),
        )

    def test_incomplete_recording_and_missing_observation_stay_unresolved(self) -> None:
        interrupted = replace(self.recording, steps=self.recording.steps[:7], end=None)
        self.assertEqual(self.audit(interrupted), Finding("unresolved", 8, "missing_step"))
        sample = self.recording.steps[7]
        missing = self.replace_step(8, replace(sample, durable=None))
        self.assertEqual(self.audit(missing), Finding("unresolved", 8, "generation"))
        unknown_event = self.replace_step(7, replace(self.recording.steps[6], reply=("event",)))
        self.assertEqual(self.audit(unknown_event), Finding("unresolved", 7, "reply"))

    def test_wrong_identity_and_missing_crash_confirmation(self) -> None:
        changed = replace(self.recording.identity, scenario="Unbound")
        self.assertEqual(
            self.audit(replace(self.recording, identity=changed)),
            Finding("mismatch", 0, "identity"),
        )
        crash = self.recording.steps[3]
        recording = self.replace_step(4, replace(crash, exitcode=None))
        self.assertEqual(self.audit(recording), Finding("mismatch", 4, "process"))

    def test_partial_ack_and_complete_end_have_distinct_outcomes(self) -> None:
        ack = self.recording.steps[7]
        next_event = self.recording.steps[6]
        partial = self.replace_step(8, replace(ack, reply=("ack",)))
        ended = self.replace_step(7, replace(next_event, reply=("end",)))
        self.assertEqual(self.audit(partial), Finding("unresolved", 8, "reply"))
        self.assertEqual(self.audit(ended), Finding("mismatch", 7, "reply"))

    def test_wrong_ack_disposition_without_storage_divergence_is_detected(self) -> None:
        stale_ack = self.recording.steps[7]
        recording = self.replace_step(8, replace(stale_ack, reply=("ack", "accepted")))
        self.assertEqual(self.audit(recording), Finding("mismatch", 8, "acknowledgment"))

    def test_capture_preserves_partial_record_when_durable_reader_times_out(self) -> None:
        def observer(path: Path) -> StoredState:
            observed = observed_storage(path)
            if observed["reset"] == "Requested":
                raise TimeoutError("observer deadline")
            return observed

        with tempfile.TemporaryDirectory() as directory:
            recording = capture(
                Path(directory) / "interrupted.sqlite", self.recording.identity, observer
            )
        self.assertEqual(len(recording.steps), 2)
        self.assertEqual(recording.steps[-1].command, ("request_reset",))
        self.assertIsNone(recording.steps[-1].durable)
        self.assertEqual(recording.interruption, "TimeoutError: observer deadline")
        self.assertEqual(self.audit(recording), Finding("unresolved", 2, "generation"))

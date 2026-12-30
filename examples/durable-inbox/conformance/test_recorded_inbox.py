import sqlite3
from dataclasses import replace
from multiprocessing.connection import Connection
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

import receiver
from inbox_records import Disposition, Storage
from plan import SAFE_SCOPE, sha256
from record_inbox import Command, record
from record_operation import verify
from recorded_policy import compare
from recording_cases import CRASH_AND_RETRY, RETRY_BEFORE_AND_AFTER_CRASH, SOURCE, evidence
from recording_exports.contract import Json, digest, encode
from replay_minimization import observed_fields, schedule, unique_object
from split_run import observed_storage


def wrong_marker_disposition(path: Path, variant: str, port: Connection) -> None:
    deliver_split = receiver.deliver_split

    def wrong_reply(
        db: sqlite3.Connection, request: str, channel: Connection
    ) -> Disposition | None:
        result = deliver_split(db, request, channel)
        return "deduplicated" if result == "applied" else result

    with patch.object(receiver, "deliver_split", new=wrong_reply):
        receiver.serve(path, variant, port)


class InboxRecordingTests(TestCase):
    def test_operation_check_requires_the_recorded_design_identity(self) -> None:
        storage = {"application_rows": {"First": 1}, "markers": []}
        physical: Json = {
            "initial": {"application_rows": {}, "markers": []},
            "after_effect": storage,
            "boundary": storage,
            "reply": "ack",
            "receiver_exit": None,
        }
        mapping = b"operation mapping"
        source = SOURCE.read_bytes()
        identity: Json = {
            "source_sha256": digest(source),
            "scenario": "Split",
            "property": "AtMostOnce",
            "instance": {
                "scope": SAFE_SCOPE,
                "bindings": [{"name": "policy", "value": "EffectFirst"}],
            },
            "implementation_revision": "receiver revision",
            "mapping_revision": "mapping revision",
            "mapping_sha256": digest(mapping),
            "completion": "complete",
        }
        recording = encode(identity)
        original: Json = {
            **identity,
            "schema": "model-workbench/operation-recording-check/v1",
            "recording_sha256": digest(recording),
            "result": {"status": "mismatch", "step": 2},
        }
        changes: list[tuple[str, object]] = [
            ("property", "AcknowledgedPersist"),
            ("instance", {"scope": SAFE_SCOPE, "bindings": []}),
            ("implementation_revision", "another receiver"),
            ("mapping_revision", "another mapping"),
        ]
        for field, value in [("", None), *changes]:
            with self.subTest(field=field), TemporaryDirectory() as directory:
                output = Path(directory)
                for name, data in (
                    ("inbox.model", source),
                    ("mapping.json", mapping),
                    ("recording.json", recording),
                ):
                    (output / name).write_bytes(data)
                report = original.copy()
                if field:
                    report[field] = value
                with patch(
                    "record_operation.subprocess.run",
                    return_value=CompletedProcess([], 1, stdout=encode(report), stderr=b""),
                ):
                    if field:
                        with self.assertRaisesRegex(ValueError, "does not identify"):
                            verify(output, Path("workbench"), "missing-marker", 1, physical)
                    else:
                        verify(output, Path("workbench"), "missing-marker", 1, physical)

    def test_reducer_replay_rejects_changed_instance_before_running_sqlite(self) -> None:
        command = {"action": "submit", "request": "second"}
        initial = {"phase": "running", "applications": [0, 0], "markers": [False, False]}
        binding = {"kind": "atom", "value": {"sort": "Policy", "name": "Atomic"}}
        digest = sha256(SOURCE)
        report = {
            "commands": [command],
            "recording": {
                "version": 1,
                "receiver": "volatile",
                "initial": initial,
                "steps": [{"command": command, "observed": initial}],
                "identity": {
                    "policy": "safe",
                    "property": "AtMostOnce",
                    "source_sha256": digest,
                    "projection": "effects_and_replies",
                    "instance": {
                        "scope": SAFE_SCOPE,
                        "bindings": [{"name": "policy", "value": binding}],
                    },
                },
            },
        }
        self.assertEqual(
            schedule(report, digest, "volatile").commands, (Command("submit", "Second"),)
        )
        binding["value"] = {"sort": "Policy", "name": "VolatileDedup"}
        with self.assertRaisesRegex(ValueError, "wrong Safe instance"):
            schedule(report, digest, "volatile")

    def test_reducer_replay_rejects_coerced_storage_fields(self) -> None:
        with self.assertRaisesRegex(ValueError, "integer application counts"):
            observed_fields({"applications": [False, 1], "markers": [False, False]})
        with self.assertRaisesRegex(ValueError, "Boolean durable markers"):
            observed_fields({"applications": [0, 1], "markers": [0, False]})
        with self.assertRaisesRegex(ValueError, "duplicate field"):
            unique_object([("target", "first"), ("target", "second")])

    def test_independent_schedules_exercise_both_policies_and_restart(self) -> None:
        report, code = evidence("test")
        self.assertEqual((report["status"], code), ("controls_confirmed", 0))

    def test_volatile_marker_deduplicates_only_before_restart(self) -> None:
        recording = record(RETRY_BEFORE_AND_AFTER_CRASH, "volatile")
        first_retry = recording.checkpoints[2].observed
        second_retry = recording.checkpoints[5].observed
        self.assertEqual(
            (first_retry.reply, first_retry.application_rows), ("deduplicated", {"First": 1})
        )
        self.assertEqual(
            (second_retry.reply, second_retry.application_rows), ("applied", {"First": 2})
        )
        difference = compare(recording, "Safe", SOURCE)
        self.assertEqual(
            (difference.status, difference.step, difference.differences),
            ("mismatch", 2, ("markers",)),
        )
        self.assertEqual(first_retry.markers, [])
        self.assertEqual(second_retry.markers, [])

    def test_short_budget_leaves_atomic_disagreement_unresolved(self) -> None:
        recording = record(CRASH_AND_RETRY, "split")
        before = compare(recording, "Safe", SOURCE, max_steps=1)
        self.assertEqual((before.status, before.reason), ("unresolved", "step_limit"))
        exact = compare(recording, "Safe", SOURCE, max_steps=2)
        self.assertEqual((exact.status, exact.step, exact.action), ("mismatch", 2, "commit"))
        self.assertEqual(exact.differences[0], "markers")
        self.assertIsNotNone(exact.observed)
        self.assertEqual(recording.checkpoints[-1].observed.application_rows, {"First": 2})

    def test_interrupted_prefix_retains_earlier_comparison(self) -> None:
        recording = record(CRASH_AND_RETRY, "split")
        prefix = replace(recording, checkpoints=recording.checkpoints[:2], interruption="timeout")
        self.assertEqual(compare(prefix, "Safe", SOURCE).status, "mismatch")
        unresolved = compare(prefix, "Split", SOURCE)
        self.assertEqual(
            (unresolved.status, unresolved.reason), ("unresolved", "incomplete_recording")
        )

    def test_sqlite_observation_timeout_retains_the_actual_delivery_reply(self) -> None:
        reads = 0

        def delayed_storage(path: Path) -> Storage:
            nonlocal reads
            reads += 1
            if reads == 3:
                raise TimeoutError("observation timed out after delivery")
            return observed_storage(path)

        with patch("record_inbox.observed_storage", side_effect=delayed_storage):
            recording = record(CRASH_AND_RETRY, "split")
        self.assertEqual(len(recording.checkpoints), 1)
        self.assertEqual(recording.interrupted_reply, "effect_committed")
        result = compare(recording, "Safe", SOURCE)
        self.assertEqual((result.status, result.reason), ("unresolved", "incomplete_recording"))

    def test_changed_identity_and_wrong_source_are_distinct_from_disagreement(self) -> None:
        recording = record(CRASH_AND_RETRY, "split")
        renamed = replace(
            recording, schedule=(Command("submit", "Second"), *recording.schedule[1:])
        )
        with self.assertRaisesRegex(ValueError, "supplied schedule"):
            compare(renamed, "Safe", SOURCE)
        with TemporaryDirectory() as scratch:
            wrong = Path(scratch) / SOURCE.name
            wrong.write_bytes(SOURCE.read_bytes() + b"\n")
            with self.assertRaisesRegex(ValueError, "pinned model source"):
                compare(recording, "Split", wrong)

    def test_aggregate_timeout_is_unresolved_and_keeps_partial_cases(self) -> None:
        reads = 0

        def delayed_storage(path: Path) -> Storage:
            nonlocal reads
            reads += 1
            if reads == 3:
                raise TimeoutError("observation timed out after delivery")
            return observed_storage(path)

        with patch("record_inbox.observed_storage", side_effect=delayed_storage):
            report, code = evidence("test")
        self.assertEqual((report["status"], code), ("unresolved", 3))
        self.assertIsInstance(report["cases"], list)

    def test_early_barrier_timeout_cannot_satisfy_the_injected_read_control(self) -> None:
        baseline = record(CRASH_AND_RETRY, "durable")
        interrupted = replace(
            baseline,
            checkpoints=baseline.checkpoints[:1],
            interruption="receiver barrier timed out",
        )
        with patch("recording_cases.record_read_timeout", return_value=interrupted):
            report, code = evidence("test")
        self.assertEqual((report["status"], code), ("unresolved", 3))

    def test_fabricated_crash_or_restart_process_is_invalid(self) -> None:
        recording = record(CRASH_AND_RETRY, "split")
        checkpoints = recording.checkpoints
        no_death = replace(checkpoints[2], exit_code=None)
        with self.assertRaisesRegex(ValueError, "process evidence"):
            compare(
                replace(recording, checkpoints=(*checkpoints[:2], no_death, *checkpoints[3:])),
                "Split",
                SOURCE,
            )
        old_process = replace(checkpoints[3], pid=recording.initial_pid)
        with self.assertRaisesRegex(ValueError, "new receiver PID"):
            compare(
                replace(recording, checkpoints=(*checkpoints[:3], old_process, *checkpoints[4:])),
                "Split",
                SOURCE,
            )

    def test_valid_but_wrong_marker_reply_is_recorded_as_a_disagreement(self) -> None:
        schedule = (*CRASH_AND_RETRY[:2], Command("record_marker", "First"))
        recording = record(schedule, "split", target=wrong_marker_disposition)
        result = compare(recording, "Split", SOURCE)
        self.assertEqual(
            (result.status, result.step, result.differences), ("mismatch", 3, ("reply",))
        )
        self.assertEqual(recording.checkpoints[-1].observed.reply, "deduplicated")

    def test_independently_observed_rows_reject_stale_or_misidentified_values(self) -> None:
        recording = record(CRASH_AND_RETRY, "durable")
        self.assertEqual(compare(recording, "Safe", SOURCE).status, "matched")
        submitted, delivered, *remaining = recording.checkpoints
        self.assertEqual(delivered.observed.application_rows, {"First": 1})
        self.assertEqual(delivered.observed.markers, ["First"])
        for observed in (
            replace(delivered.observed, application_rows=submitted.observed.application_rows),
            replace(delivered.observed, application_rows={"Second": 1}),
        ):
            with self.subTest(observed=observed):
                changed = replace(
                    recording,
                    checkpoints=(submitted, replace(delivered, observed=observed), *remaining),
                )
                checked = compare(changed, "Safe", SOURCE)
                self.assertEqual(
                    (checked.status, checked.step, checked.differences),
                    ("mismatch", 2, ("application_rows",)),
                )

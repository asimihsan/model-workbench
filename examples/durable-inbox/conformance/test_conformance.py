import contextlib
import hashlib
import io
import json
import signal
import sqlite3
import sys
import tempfile
import unittest
from collections.abc import Sequence
from multiprocessing.connection import Connection
from pathlib import Path
from typing import BinaryIO
from unittest.mock import Mock, patch

import plan
import run
from inbox_records import JsonObject


def rows() -> list[plan.Row]:
    return [
        plan.Row(action, identity, phase, (int(index >= 2), 0), ())
        for index, ((action, identity), phase) in enumerate(
            zip(
                plan.SHAPE,
                ("Running", "Running", "Running", "Down", "Restarted", "Restarted"),
                strict=True,
            )
        )
    ]


def malformed_barrier(_path: Path, _variant: str, port: Connection) -> None:
    with contextlib.closing(port):
        port.send(("ready",))
        port.recv()
        port.send(("ack", "First"))
        port.recv()


def extra_ack(_path: Path, _variant: str, port: Connection) -> None:
    with contextlib.closing(port):
        port.send(("ready",))
        port.recv()
        port.send(("parked", "First", "applied"))
        port.send(("ack", "First"))
        port.recv()


def stalled_barrier(_path: Path, _variant: str, port: Connection) -> None:
    with contextlib.closing(port):
        port.send(("ready",))
        port.recv()
        port.recv()


def exits_after_ready(_path: Path, _variant: str, port: Connection) -> None:
    with contextlib.closing(port):
        port.send(("ready",))


class ReceiverTests(unittest.TestCase):
    def test_same_connection_deduplicates_both_policies(self) -> None:
        for variant in ("durable", "volatile"):
            with self.subTest(variant=variant):
                result = run.same_connection(variant)
                self.assertTrue(result["matched"])
                self.assertEqual(result["first_rows"], {"First": 1})
                self.assertEqual(result["retry_rows"], {"First": 1})

    def test_exact_restart_difference_preserves_all_six_checkpoints(self) -> None:
        for variant in ("durable", "volatile", "durable"):
            with self.subTest(variant=variant):
                result = run.execute(rows(), variant)
                history = result["history"]
                self.assertEqual(len(history), 6)
                self.assertEqual(history[3]["exit_code"], -signal.SIGKILL)
                self.assertEqual([state["generation"] for state in history], [1, 1, 1, 1, 2, 2])
                self.assertEqual(
                    [state["observed"]["application_rows"] for state in history[:5]],
                    [{}, {}, {"First": 1}, {"First": 1}, {"First": 1}],
                )
                if variant == "volatile":
                    self.assertEqual(result["last_matching_step"], 4)
                    self.assertTrue(run.correct_control(result))
                    self.assertEqual(history[-1]["observed"]["application_rows"], {"First": 2})
                else:
                    self.assertEqual(result["last_matching_step"], 5)
                    self.assertEqual(result["status"], "matched")

    def test_duplicate_effect_is_detected_even_if_the_receiver_reports_deduplication(self) -> None:
        counts_at = run.counts_at
        for request, expected in (
            ("First", {"First": 2}),
            ("Unexpected", {"First": 1, "Unexpected": 1}),
        ):
            checkpoint = 0

            def inject_effect(path: Path, request: str = request) -> dict[str, int]:
                nonlocal checkpoint
                checkpoint += 1
                if checkpoint == 6:
                    with contextlib.closing(sqlite3.connect(path, isolation_level=None)) as db:
                        db.execute("INSERT INTO effects(request) VALUES(?)", (request,))
                return counts_at(path)

            with (
                self.subTest(request=request),
                patch.object(run, "counts_at", side_effect=inject_effect),
            ):
                result = run.execute(rows(), "durable")
                self.assertEqual(result["status"], "mismatch")
                self.assertEqual(result["step"], 5)
                observed = result["history"][-1]["observed"]
                self.assertEqual(observed["application_rows"], expected)
                self.assertEqual(observed["disposition"], "deduplicated")
                self.assertFalse(run.correct_control(result))

    def test_wrong_identity_and_early_ack_start_no_worker(self) -> None:
        valid = rows()
        for last in (
            valid[-1]._replace(identity="Second"),
            valid[-1]._replace(acknowledged=("First",)),
            valid[-1]._replace(action="ack"),
        ):
            modified = [*valid[:-1], last]
            with patch.object(run, "Worker") as worker, self.assertRaises(ValueError):
                run.execute(modified, "durable")
            worker.assert_not_called()

    def test_worker_protocol_failure_timeout_and_early_exit(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            database = Path(directory, "test.sqlite")
            for target, error in ((malformed_barrier, ValueError), (stalled_barrier, TimeoutError)):
                worker = run.Worker(database, "durable", target=target)
                try:
                    if target is stalled_barrier:
                        worker.deadline = 0.05
                    with self.assertRaises(error):
                        worker.deliver("First")
                finally:
                    worker.abort()

            worker = run.Worker(database, "durable", target=exits_after_ready)
            worker.process.join(5)
            self.assertFalse(worker.process.is_alive())
            with self.assertRaisesRegex(ValueError, "before teardown"):
                worker.close()

    def test_unexpected_ack_is_detected_before_crashing_the_worker(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            worker = run.Worker(Path(directory, "test.sqlite"), "durable", target=extra_ack)
            try:
                self.assertEqual(worker.deliver("First"), "applied")
                self.assertTrue(worker.pipe.poll(5))
                with self.assertRaisesRegex(ValueError, "unexpected output"):
                    worker.crash()
                self.assertTrue(worker.process.is_alive())
            finally:
                worker.abort()

    def test_cli_preflight_error_and_cutoff_never_start_a_worker(self) -> None:
        for error, code, status in (
            (ValueError("invalid native evidence"), 2, "error"),
            (TimeoutError("native work cutoff"), 3, "inconclusive"),
        ):
            output = io.StringIO()
            argv = ["run.py", "--workbench", "missing", "--revision", "a" * 40]
            with (
                patch.object(sys, "argv", argv),
                patch.object(run, "load_plan", side_effect=error),
                patch.object(run, "Worker") as worker,
                contextlib.redirect_stdout(output),
            ):
                self.assertEqual(run.main(), code)
                worker.assert_not_called()
            decoded = json.loads(output.getvalue())
            self.assertEqual(decoded["status"], status)
            self.assertEqual(decoded["results"], [])

    def test_ack_buffered_during_death_is_detected_before_discarding_the_channel(self) -> None:
        worker = run.Worker.__new__(run.Worker)
        worker.deadline = 1.0
        worker.killed = False
        process = Mock()
        process.is_alive.side_effect = [True, False]
        process.exitcode = -signal.SIGKILL
        worker.process = process
        pipe = Mock()
        pipe.poll.side_effect = [False, True]
        pipe.recv.return_value = ("ack", "First")
        worker.pipe = pipe
        with self.assertRaisesRegex(ValueError, "unexpected output"):
            worker.crash()
        process.kill.assert_called_once_with()
        pipe.close.assert_not_called()

    def test_failed_independent_read_reports_an_error_and_allows_a_fresh_run(self) -> None:
        output = io.StringIO()
        argv = ["run.py", "--workbench", "trusted", "--revision", "a" * 40]
        with (
            patch.object(sys, "argv", argv),
            patch.object(run, "load_plan", return_value=(rows(), {})),
            patch.object(run, "counts_at", side_effect=sqlite3.OperationalError("read failed")),
            contextlib.redirect_stdout(output),
        ):
            self.assertEqual(run.main(), 2)
        self.assertEqual(json.loads(output.getvalue())["status"], "error")
        self.assertEqual(run.execute(rows(), "durable")["status"], "matched")

    def test_single_target_exit_and_json_agree(self) -> None:
        argv = ["run.py", "--workbench", "trusted", "--revision", "a" * 40, "--target", "durable"]
        for control_matches, execution_status, expected_status, code in (
            (True, "matched", "matched", 0),
            (False, "matched", "mismatch", 1),
            (True, "mismatch", "mismatch", 1),
        ):
            output = io.StringIO()
            with (
                self.subTest(control=control_matches, execution=execution_status),
                patch.object(sys, "argv", argv),
                patch.object(run, "load_plan", return_value=(rows(), {})),
                patch.object(run, "same_connection", return_value={"matched": control_matches}),
                patch.object(run, "execute", return_value={"status": execution_status}),
                contextlib.redirect_stdout(output),
            ):
                self.assertEqual(run.main(), code)
                report = json.loads(output.getvalue())
                self.assertEqual(report["status"], expected_status)
                self.assertEqual(report["results"][0]["status"], execution_status)

    def test_strict_handoff_preserves_identity_work_and_case_shape(self) -> None:
        def atom(sort: str, name: str) -> JsonObject:
            return {"kind": "atom", "value": {"sort": sort, "name": name}}

        def bindings(**values: JsonObject) -> list[JsonObject]:
            return [{"name": name, "value": value} for name, value in values.items()]

        def snapshot(row: plan.Row) -> list[JsonObject]:
            names = ("Never", "Once", "Repeated")
            return bindings(
                phase=atom("Phase", row.phase),
                applications={
                    "kind": "map",
                    "value": [
                        [atom("Request", request), atom("Count", names[count])]
                        for request, count in zip(plan.IDS, row.counts, strict=True)
                    ],
                },
                acknowledged={"kind": "set", "value": []},
            )

        expected = rows()
        handoff: JsonObject = {
            "source_sha256": plan.SOURCE,
            "scenario": "Safe",
            "instance": {
                "scope": plan.SAFE_SCOPE,
                "bindings": bindings(policy=atom("Policy", "Atomic")),
            },
            "monitor": {
                "trigger": "CrashBeforeAck",
                "signal": plan.grounded_call("recover"),
                "clearing_call": plan.grounded_call("ack", for_request=True),
                "terminal_call": plan.grounded_call("duplicate", for_request=True),
            },
            "witness": {
                "initial": snapshot(expected[0]),
                "steps": [
                    {
                        "action": row.action,
                        "arguments": plan.grounded_call(
                            row.action, for_request=row.identity is not None
                        )["arguments"],
                        "destination": snapshot(row),
                    }
                    for row in expected[1:]
                ],
            },
            "indices": {"signal": 3, "terminal": 4},
            "work": {"pin": "1", "search": "1", "replay": "1"},
        }
        self.assertEqual(plan.decode(handoff), tuple(expected))
        malformed = json.loads(json.dumps(handoff))
        malformed["witness"]["steps"][0]["arguments"][0]["value"]["value"]["name"] = 1
        with self.assertRaisesRegex(TypeError, "invalid atom name"):
            plan.decode(malformed)
        payload = json.dumps(handoff).encode()
        with tempfile.TemporaryDirectory() as directory:
            producer = Path(directory) / "inbox_case"
            producer.write_bytes(b"compiled producer")

            def emit(
                _args: Sequence[Path | str], *, check: bool, stdout: BinaryIO, timeout: int
            ) -> Mock:
                stdout.write(payload)
                return Mock(returncode=0)

            with patch.object(plan.subprocess, "run", side_effect=emit):
                decoded, provenance = plan.load_plan(producer, "a" * 40)
            self.assertEqual(decoded, tuple(expected))
            self.assertEqual(provenance["handoff_sha256"], hashlib.sha256(payload).hexdigest())
        for scope in ({}, plan.SAFE_SCOPE | {"Request": ["Second", "First"]}):
            with self.assertRaisesRegex(ValueError, "wrong Safe scope"):
                plan.decode(handoff | {"instance": handoff["instance"] | {"scope": scope}})
        for change in (
            {"indices": {"signal": 2, "terminal": 4}},
            {"source_sha256": "wrong"},
            {"scenario": "Forgotten"},
            {"work": {"pin": "0", "search": "1", "replay": "1"}},
        ):
            with self.assertRaises(ValueError):
                plan.decode(handoff | change)

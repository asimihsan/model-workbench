"""Exercise the receiver controls with real process death and a synthetic handoff."""

import json
import os
import signal
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import Mock, patch

from replay_conformance import Control, execute, observed_storage, verify_handoff
from replay_records import Execution, ModelReceipt, Oracle
from schedule import BOUND, MODEL, UNBOUND, digest, project
from test_schedule import witness_for
from worker import Worker


@unittest.skipUnless(os.name == "posix", "requires SIGKILL")
class SqliteRecoveryTest(unittest.TestCase):
    def run_schedule(self, variant: str, oracle: Oracle) -> Execution:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "delivery.sqlite"
            return execute(path, variant, project(witness_for(oracle), oracle))

    def test_join_deadlines_are_distinct_from_wrong_exit_status(self) -> None:
        worker = object.__new__(Worker)
        worker.process = Mock()
        worker.channel = Mock()
        worker.deadline = 1
        worker.process.is_alive.return_value = True
        worker.channel.poll.return_value = False
        worker.exitcode = None
        for method in [worker.crash, worker.stop]:
            with (
                self.subTest(method=method.__name__),
                patch.object(Worker, "call", return_value=("stopped",)),
            ):
                worker.process.exitcode = None
                with self.assertRaises(TimeoutError):
                    method()
                worker.process.exitcode = 9
                with self.assertRaises(ValueError):
                    method()

    def test_reset_survives_and_old_confirmation_diverges(self) -> None:
        bound = self.run_schedule("bound", BOUND)
        unbound = self.run_schedule("unbound", UNBOUND)
        for result in (bound, unbound):
            self.assertTrue(result["matched"])
            self.assertEqual(result["next_after_case"], ("end",))
            crash, restart = result["history"][4:6]
            self.assertEqual(crash["exitcode"], -signal.SIGKILL)
            self.assertIsNone(restart["exitcode"])
            self.assertNotEqual(crash["pid"], restart["pid"])
            for step in (crash, restart):
                actual = step["observed"]
                self.assertEqual(actual["reset"], "Accepted")
                self.assertEqual(actual["cursor"], "Empty")
                self.assertEqual(actual["generation"], "Renewed")

        self.assertEqual(bound["history"][8]["observed"]["lastAck"], "Rejected")
        self.assertEqual(unbound["history"][8]["observed"]["lastAck"], "AcceptedStale")
        self.assertEqual(unbound["history"][8]["observed"]["cursor"], "Second")
        self.assertEqual(unbound["history"][8]["observed"]["sent"], "First")
        self.assertEqual(bound["history"][11]["observed"]["sent"], "Second")

    def test_the_fault_does_not_pass_the_repaired_schedule(self) -> None:
        result = self.run_schedule("unbound", BOUND)
        self.assertFalse(result["matched"])
        self.assertEqual(result["history"][-1]["position"], 8)
        self.assertEqual(result["history"][-1]["observed"]["lastAck"], "AcceptedStale")

    def test_invalid_durable_numbers_cannot_alias_valid_positions(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "delivery.sqlite"
            with closing(sqlite3.connect(path, isolation_level=None)) as database:
                database.execute("CREATE TABLE delivery(singleton, generation, cursor, reset)")
                for singleton, generation, cursor in [(1, -1, 0), (1, 1, -3), (9, 1, 0)]:
                    with self.subTest(row=(singleton, generation, cursor)):
                        database.execute("DELETE FROM delivery")
                        database.execute(
                            "INSERT INTO delivery VALUES (?, ?, ?, 'Accepted')",
                            (singleton, generation, cursor),
                        )
                        with self.assertRaisesRegex(
                            ValueError, "Invalid persistent delivery record"
                        ):
                            observed_storage(path)

    def test_transport_generation_must_have_integer_type(self) -> None:
        control = object.__new__(Control)
        worker = Mock()
        worker.call.return_value = ("event", False, 2)
        control._worker = worker
        with self.assertRaisesRegex(ValueError, "Wrong delivery"):
            control.send(0, 2)

    def test_substituted_handoff_files_are_rejected(self) -> None:
        source, trace = b"model", b"trace"
        case: ModelReceipt = {
            "schema": "model-workbench/replay-identity-case/v1",
            "engine": {},
            "source_sha256": digest(source),
            "bound_safety": {},
            "cases": [
                {
                    "scenario": "Bound",
                    "property": "DeliveredAfterStale",
                    "verdict": "found",
                    "trace_file": "witness.json",
                    "trace": {"sha256": digest(trace)},
                    "replay_work": "1",
                    "schedule": {"initial": [], "steps": []},
                }
            ],
        }
        encoded = (json.dumps(case, indent=2) + "\n").encode()
        files = {"case.json": encoded, MODEL.name: source, "witness.json": trace}
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            for name, contents in files.items():
                (output / name).write_bytes(contents)
            self.assertEqual(verify_handoff(case, output), digest(encoded))
            for name, contents in files.items():
                with self.subTest(substituted=name):
                    (output / name).write_bytes(b"substituted")
                    with self.assertRaisesRegex(
                        ValueError, "changed during the implementation run"
                    ):
                        verify_handoff(case, output)
                    (output / name).write_bytes(contents)

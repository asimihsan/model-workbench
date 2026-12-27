import json
import signal
import sqlite3
import unittest
from multiprocessing.connection import Connection
from pathlib import Path
from unittest.mock import patch

import plan
import receiver
import split_plan
import split_run
from inbox_records import JsonObject
from test_conformance import rows as atomic_rows


def atom(sort: str, name: str) -> JsonObject:
    return {"kind": "atom", "value": {"sort": sort, "name": name}}


def split_handoff(request: str = "First") -> JsonObject:
    empty = {"kind": "set", "value": []}
    req = atom("Request", request)
    bindings = [{"name": "policy", "value": atom("Policy", "EffectFirst")}]
    states = []
    for i, (phase, count) in enumerate(zip(split_plan.PHASES, split_plan.COUNTS, strict=True)):
        state = {
            "phase": atom("Phase", phase),
            "applications": {
                "kind": "map",
                "value": [
                    [
                        atom("Request", name),
                        atom(
                            "Count",
                            ("Never", "Once", "Repeated")[count] if name == request else "Never",
                        ),
                    ]
                    for name in plan.IDS
                ],
            },
            "acknowledged": empty,
            "inbox": empty,
            "pending": atom("Write", f"AwaitingMarker({request})" if i in (2, 5) else "Idle"),
        }
        states.append([{"name": name, "value": value} for name, value in state.items()])
    witness = {
        "initial": states[0],
        "steps": [
            {
                "action": action,
                "arguments": [{"name": "r", "value": req}] if action in {"submit", "apply"} else [],
                "destination": state,
            }
            for action, state in zip(split_plan.ACTIONS[1:], states[1:], strict=True)
        ],
    }
    trace = {
        "version": 1,
        "payload": {
            "source_sha256": plan.SOURCE,
            "model": "DurableInbox",
            "scenario": "Split",
            "property": "AtMostOnce",
            "bindings": bindings,
            "witness": witness,
        },
    }
    return {
        "source_sha256": plan.SOURCE,
        "scenario": "Split",
        "property": "AtMostOnce",
        "instance": {"scope": plan.SAFE_SCOPE, "bindings": bindings},
        "request": request,
        "trace_json": json.dumps(trace),
        "work": {"atomic_check": "10", "search": "11", "replay": "12"},
    }


def fake_early_effect_barrier(path: Path, _variant: str, port: Connection) -> None:
    # Reuse the real worker's setup, but announce the barrier without writing.
    def no_effect(_db: sqlite3.Connection, request: str, channel: Connection) -> None:
        channel.send(("effect_committed", request))
        channel.recv()

    with patch.object(receiver, "deliver_split", new=no_effect):
        receiver.serve(path, "split", port)


class SplitConformanceTests(unittest.TestCase):
    def test_real_sqlite_observes_the_split_window_and_restart(self) -> None:
        expected_counts = {
            "atomic": [0, 0, 1, 1, 1, 1],
            "split": [0, 0, 1, 1, 1, 2],
            "marker_committed": [0, 0, 1, 1, 1, 1],
        }
        results = {}
        for variant, counts in expected_counts.items():
            with self.subTest(variant=variant):
                rows = split_plan.decode(split_handoff()) if variant == "split" else atomic_rows()
                result = split_run.execute(rows, variant)
                results[variant] = result
                self.assertEqual(result["status"], "matched")
                history = result["history"]
                self.assertEqual(
                    [sum(row["observed"]["application_rows"].values()) for row in history], counts
                )
                self.assertEqual(history[3]["exit_code"], -signal.SIGKILL)
                self.assertNotEqual(history[3]["receiver_pid"], history[4]["receiver_pid"])
                self.assertEqual([row["generation"] for row in history], [1, 1, 1, 1, 2, 2])
        atomic, split = results["atomic"], results["split"]
        self.assertEqual(split_run.first_storage_difference(atomic, split, "markers"), 2)
        self.assertEqual(split_run.first_storage_difference(atomic, split, "application_rows"), 5)
        marker = results["marker_committed"]["history"]
        self.assertEqual(
            marker[2]["before_marker"], {"application_rows": {"First": 1}, "markers": []}
        )
        self.assertEqual(marker[2]["observed"]["markers"], ["First"])
        self.assertEqual(marker[-1]["observed"]["disposition"], "deduplicated")

    def test_a_fake_effect_barrier_cannot_start_the_crash(self) -> None:
        with (
            patch.object(split_run.Worker, "crash", side_effect=AssertionError("unexpected crash")),
            self.assertRaisesRegex(ValueError, "effect barrier lacks"),
        ):
            split_run.execute(
                split_plan.decode(split_handoff()),
                "split",
                target=fake_early_effect_barrier,
            )

    def test_wrong_schedule_is_rejected_before_launch(self) -> None:
        for key, value in (("source_sha256", "wrong"), ("request", "Second")):
            with self.subTest(key=key):
                forged = split_handoff() | {key: value}
                with self.assertRaises(ValueError):
                    split_plan.decode(forged)
        rows = split_plan.decode(split_handoff())
        with (
            patch.object(split_run, "Worker", side_effect=AssertionError("unexpected worker")),
            self.assertRaisesRegex(ValueError, "changed request"),
        ):
            split_run.execute((*rows[:-1], rows[-1]._replace(identity="Second")), "split")

    def test_cutoff_at_either_producer_does_not_start_a_worker(self) -> None:
        with (
            patch.object(
                split_run.sys,
                "argv",
                ["split", "--workbench", str(Path("fake")), "--revision", "a" * 40],
            ),
            patch.object(plan, "load_plan", return_value=(atomic_rows(), {})),
            patch.object(split_plan, "load_plan", side_effect=TimeoutError("model work cutoff")),
            patch.object(split_run, "Worker", side_effect=AssertionError("unexpected worker")),
            patch("builtins.print"),
        ):
            self.assertEqual(split_run.main(), 3)

    def test_valid_split_witness_for_a_different_request_starts_no_worker(self) -> None:
        source = {"producer_sha256": "same-producer"}
        split_rows = split_plan.decode(split_handoff("Second"))
        with (
            patch.object(
                split_run.sys, "argv", ["split", "--workbench", "fake", "--revision", "a" * 40]
            ),
            patch.object(plan, "load_plan", return_value=(atomic_rows(), source)),
            patch.object(split_plan, "load_plan", return_value=(split_rows, source)),
            patch.object(split_run, "Worker", side_effect=AssertionError("unexpected worker")),
            patch("builtins.print") as output,
        ):
            self.assertEqual(split_run.main(), 2)
        self.assertIn("paired schedules use different requests", output.call_args.args[0])

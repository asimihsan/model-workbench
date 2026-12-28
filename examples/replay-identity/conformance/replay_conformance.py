"""Compare SQLite recovery with two independently replayed model schedules."""

import argparse
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import closing
from dataclasses import asdict
from pathlib import Path
from typing import Literal, cast

from recording import Identity, capture, verify
from replay_records import (
    Acknowledgment,
    Comparison,
    Event,
    Execution,
    ModelReceipt,
    Observation,
    ObservedState,
    RawBindings,
    Schedule,
    StateValue,
    StoredState,
)
from schedule import MODEL, digest, qualify
from worker import Worker

POSITIONS = ("Empty", "First", "Second")
GENERATIONS = ("Original", "Renewed")


def observed_storage(path: Path) -> StoredState:
    uri = f"{path.resolve().as_uri()}?mode=ro"
    with closing(sqlite3.connect(uri, uri=True, isolation_level=None, timeout=2)) as reader:
        rows = reader.execute(
            "SELECT singleton, generation, cursor, reset FROM delivery"
        ).fetchall()
    if len(rows) != 1:
        raise ValueError("Unexpected persistent delivery records")
    singleton, generation, cursor, reset = rows[0]
    if (
        type(singleton) is not int
        or singleton != 1
        or type(generation) is not int
        or generation not in range(len(GENERATIONS))
        or type(cursor) is not int
        or cursor not in range(len(POSITIONS))
        or reset not in {"Unrequested", "Requested", "Accepted"}
    ):
        raise ValueError("Invalid persistent delivery record")
    return {"generation": GENERATIONS[generation], "cursor": POSITIONS[cursor], "reset": reset}


def decoded(bindings: RawBindings) -> dict[str, StateValue]:
    return {
        binding["name"]: (
            binding["value"]["value"]["name"]
            if binding["value"]["kind"] == "atom"
            else binding["value"]["value"]
        )
        for binding in bindings
    }


class Control:
    """Observe transport events separately from the durable read-only connection."""

    def __init__(self, path: Path, variant: str) -> None:
        self.path = path
        self.variant = variant
        self._worker: Worker | None = Worker(path, variant)
        self.process = "Connected"
        self.pending: Event | None = None
        self.current: Event | None = None
        self.sent = "First"
        self.recovered = False
        self.early_stale = False
        self.last_ack = "None"
        self.acknowledgment: Acknowledgment | None = None

    @property
    def worker(self) -> Worker:
        if self._worker is None:
            raise ValueError("No worker is available for the transport operation")
        return self._worker

    def close(self) -> None:
        if self._worker is not None:
            self._worker.close()

    def observed(self) -> ObservedState:
        return {
            **observed_storage(self.path),
            "process": self.process,
            "sent": self.sent,
            "oldAckPending": self.pending is not None,
            "recovered": self.recovered,
            "earlyStale": self.early_stale,
            "lastAck": self.last_ack,
        }

    def command(self, expected: tuple[str, ...], *arguments: str) -> None:
        reply = self.worker.call(*arguments)
        if reply != expected:
            raise ValueError(f"Unexpected reply to {arguments[0]}: {reply!r}")

    def send(self, generation: int, position: int) -> Event:
        reply = self.worker.call("next")
        if (
            not isinstance(reply, tuple)
            or reply != ("event", generation, position)
            or type(reply[1]) is not int
            or type(reply[2]) is not int
        ):
            raise ValueError(f"Wrong delivery: {reply!r}")
        self.sent = POSITIONS[reply[2]]
        return cast("Event", reply[1:])

    def acknowledge(self, message: Event | None) -> bool:
        if message is None:
            raise ValueError("No observed event to acknowledge")
        reply = self.worker.call("confirm", *message)
        if reply not in {("ack", "accepted"), ("ack", "rejected")}:
            raise ValueError(f"Wrong confirmation reply: {reply!r}")
        self.acknowledgment = {
            "generation": GENERATIONS[message[0]],
            "position": POSITIONS[message[1]],
            "disposition": cast('tuple[str, Literal["accepted", "rejected"]]', reply)[1],
        }
        return reply == ("ack", "accepted")

    def step(self, action: str) -> None:
        self.acknowledgment = None
        match action:
            case "sendOriginalSecond":
                self.pending = self.send(0, 2)
            case "requestReset":
                self.command(("reset_requested",), "request_reset")
            case "acceptReset":
                self.command(("reset_persisted",), "accept_reset")
                self.sent = "Empty"
            case "crash":
                self.worker.crash()
                self.process = "Down"
                self.sent = "Empty"
                self.current = None
            case "restart":
                old = self.worker
                if old.exitcode is None:
                    raise ValueError("Restart requires a confirmed crash")
                self._worker = None
                old.close()
                self._worker = Worker(self.path, self.variant)
                if self.worker.pid == old.pid:
                    raise ValueError("Restart reused the original worker PID")
                self.process = "Disconnected"
                self.recovered = True
            case "reconnect":
                self.command(("connected",), "connect")
                self.process = "Connected"
            case "replayFirst":
                self.current = self.send(1, 1)
            case "receiveOriginalAck":
                self.early_stale = observed_storage(self.path)["cursor"] == "Empty"
                accepted = self.acknowledge(self.pending)
                self.pending = None
                self.last_ack = "AcceptedStale" if accepted else "Rejected"
            case "confirmFirst" | "confirmSecond":
                self.last_ack = "AcceptedFresh" if self.acknowledge(self.current) else "Rejected"
                self.current = None
            case "replaySecond":
                self.current = self.send(1, 2)
            case "@stutter":
                # The harness independently reads the same committed receiver state.
                pass
            case _:
                raise ValueError(f"Unknown model action: {action}")


def execute(path: Path, variant: str, schedule: Schedule, *, probe_end: bool = True) -> Execution:
    control = Control(path, variant)
    history: list[Observation] = []

    def observe(action: str | None, expected: dict[str, StateValue], position: int) -> bool:
        observed = control.observed()
        history.append(
            {
                "position": position,
                "action": action,
                "pid": control.worker.pid,
                "exitcode": control.worker.exitcode,
                "acknowledgment": control.acknowledgment,
                "expected": expected,
                "observed": observed,
            }
        )
        return observed == expected

    try:
        matched = observe(None, decoded(schedule["initial"]), 0)
        for position, step in enumerate(schedule["steps"], 1):
            if not matched:
                break
            control.step(step["action"])
            matched = observe(step["action"], decoded(step["state"]), position)
        end = control.worker.call("next") if matched and probe_end else None
        control.worker.stop()
        return {"variant": variant, "matched": matched, "history": history, "next_after_case": end}
    finally:
        control.close()


def verify_handoff(case: ModelReceipt, output: Path) -> str:
    expected_case = (json.dumps(case, indent=2) + "\n").encode()
    if (output / "case.json").read_bytes() != expected_case:
        raise ValueError("Model case changed during the implementation run")
    if digest((output / MODEL.name).read_bytes()) != case["source_sha256"]:
        raise ValueError("Model source changed during the implementation run")
    for row in case["cases"]:
        if digest((output / row["trace_file"]).read_bytes()) != row["trace"]["sha256"]:
            raise ValueError("Model trace changed during the implementation run")
    return digest(expected_case)


class UnresolvedRecording(ValueError):
    """A recording lacks enough observations to decide conformance."""


def compare(cli: Path, revision: str, output: Path) -> Comparison:
    if os.name != "posix":
        raise ValueError("This conformance case requires POSIX process death")
    case = qualify(cli, revision, output)
    expected_bound, expected_unbound = case["cases"]
    identity = Identity(
        revision,
        case["source_sha256"],
        expected_bound["scenario"],
        expected_bound["property"],
        expected_bound["trace"]["sha256"],
    )
    with tempfile.TemporaryDirectory(prefix="replay-identity-server-") as directory:
        bound = execute(Path(directory) / "bound.sqlite", "bound", expected_bound["schedule"])
        unbound = execute(
            Path(directory) / "unbound.sqlite", "unbound", expected_unbound["schedule"]
        )
        recording = capture(Path(directory) / "recorded.sqlite", identity, observed_storage)
    model_case_digest = verify_handoff(case, output)
    finding = verify(recording, identity, expected_bound["schedule"])
    recording_receipt = {
        "schema": "model-workbench/replay-identity-recording/v1",
        "model_case_sha256": model_case_digest,
        "observation_fields": ["generation", "cursor", "reset"],
        "recording": asdict(recording),
        "finding": asdict(finding),
    }
    (output / "recording.json").write_text(
        json.dumps(recording_receipt, indent=2) + "\n", encoding="utf-8"
    )
    detail = f" ({recording.interruption})" if recording.interruption else ""
    if finding.outcome == "unresolved":
        raise UnresolvedRecording(f"Recorded SQLite execution: {finding}{detail}")
    if finding.outcome != "matched":
        raise ValueError(f"Recorded SQLite execution: {finding}{detail}")
    first_difference = next(
        (
            lhs["position"]
            for lhs, rhs in zip(bound["history"], unbound["history"], strict=False)
            if lhs["observed"] != rhs["observed"]
        ),
        None,
    )
    receipt: Comparison = {
        "schema": "model-workbench/replay-identity-sqlite/v1",
        "revision": revision,
        "source_sha256": case["source_sha256"],
        "model_case_sha256": model_case_digest,
        "sqlite_version": sqlite3.sqlite_version,
        "bound": bound,
        "unbound": unbound,
        "first_policy_difference": first_difference,
    }
    (output / "sqlite.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    if not (
        bound["matched"]
        and unbound["matched"]
        and first_difference == 8
        and bound["history"][8]["acknowledgment"]
        == {
            "generation": "Original",
            "position": "Second",
            "disposition": "rejected",
        }
        and unbound["history"][8]["acknowledgment"]
        == {
            "generation": "Original",
            "position": "Second",
            "disposition": "accepted",
        }
        and bound["next_after_case"] == ("end",)
        and unbound["next_after_case"] == ("end",)
    ):
        raise ValueError("SQLite conformance controls returned an unexpected outcome")
    return receipt


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workbench", required=True, type=Path)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", required=True, type=Path)
    options = parser.parse_args()
    try:
        result = compare(options.workbench.resolve(strict=True), options.revision, options.output)
    except (TimeoutError, subprocess.TimeoutExpired, UnresolvedRecording) as error:
        print(f"Replay Identity conformance unresolved: {error}", file=sys.stderr)
        return 3
    print(
        json.dumps(
            {
                "source_sha256": result["source_sha256"],
                "sqlite_version": result["sqlite_version"],
                "first_policy_difference": result["first_policy_difference"],
                "both_models_matched": result["bound"]["matched"] and result["unbound"]["matched"],
            }
        )
    )
    return 0

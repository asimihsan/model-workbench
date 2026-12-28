"""Record a SQLite receiver run before interpreting its model actions."""

import signal
from collections.abc import Callable
from dataclasses import dataclass, replace
from pathlib import Path
from sqlite3 import Error as SQLiteError
from typing import Literal

from replay_records import RawBindings, Schedule, StoredState
from worker import Worker

Command = tuple[str | int, ...]

# This client program speaks the receiver protocol without consulting the model.
COMMANDS: tuple[Command, ...] = (
    ("next",),
    ("request_reset",),
    ("accept_reset",),
    ("crash",),
    ("restart",),
    ("connect",),
    ("next",),
    ("confirm", 0, 2),
    ("confirm", 1, 1),
    ("next",),
    ("confirm", 1, 2),
)
CALLS = {
    ("request_reset",): "requestReset",
    ("accept_reset",): "acceptReset",
    ("crash",): "crash",
    ("restart",): "restart",
    ("connect",): "reconnect",
    ("confirm", 0, 2): "receiveOriginalAck",
    ("confirm", 1, 1): "confirmFirst",
    ("confirm", 1, 2): "confirmSecond",
}
DELIVERIES = {
    (0, 2): "sendOriginalSecond",
    (1, 1): "replayFirst",
    (1, 2): "replaySecond",
}
REPLIES = {
    "requestReset": ("reset_requested",),
    "acceptReset": ("reset_persisted",),
    "crash": ("sigkill",),
    "restart": ("new_process",),
    "reconnect": ("connected",),
}


@dataclass(frozen=True)
class Identity:
    revision: str
    source_sha256: str
    scenario: str
    property_name: str
    trace_sha256: str


@dataclass(frozen=True)
class Sample:
    command: Command
    reply: object
    durable: StoredState | None
    pid: int | None
    exitcode: int | None


@dataclass(frozen=True)
class Recording:
    identity: Identity
    initial: StoredState | None
    initial_pid: int | None
    steps: tuple[Sample, ...]
    end: object
    interruption: str | None = None


@dataclass(frozen=True)
class Finding:
    outcome: Literal["matched", "mismatch", "unresolved"]
    position: int
    field: str | None = None


def capture(path: Path, identity: Identity, observe: Callable[[Path], StoredState]) -> Recording:
    worker: Worker | None = None
    initial: StoredState | None = None
    initial_pid: int | None = None
    samples: list[Sample] = []
    end = None
    interruption = None
    try:
        worker = Worker(path, "bound")
        initial_pid = worker.pid
        initial = observe(path)
        for command in COMMANDS:
            match command:
                case ("crash",):
                    worker.crash()
                    reply = ("sigkill",)
                case ("restart",):
                    old, worker = worker, None
                    old.close()
                    worker = Worker(path, "bound")
                    if worker.pid == old.pid:
                        raise ValueError("Restart reused the original worker PID")
                    reply = ("new_process",)
                case _:
                    reply = worker.call(*command)
            pending = Sample(command, reply, None, worker.pid, worker.exitcode)
            samples.append(pending)
            samples[-1] = replace(pending, durable=observe(path))
        terminal = worker.call("next")
        worker.stop()
        end = terminal
    except (EOFError, OSError, SQLiteError, ValueError) as error:
        interruption = f"{type(error).__name__}: {error}"
    finally:
        if worker is not None:
            try:
                worker.close()
            except (OSError, ValueError) as error:
                if interruption is None:
                    interruption = f"{type(error).__name__}: {error}"
                    end = None
    return Recording(identity, initial, initial_pid, tuple(samples), end, interruption)


def action_of(sample: Sample) -> str | None:
    if sample.command != ("next",):
        if any(type(part) not in (int, str) for part in sample.command):
            return None
        return CALLS.get(sample.command)
    match sample.reply:
        case ("event", generation, position) if type(generation) is int and type(position) is int:
            return DELIVERIES.get((generation, position))
        case _:
            return None


def durable_difference(
    actual: StoredState | None, bindings: RawBindings, position: int
) -> Finding | None:
    expected = {item["name"]: item["value"] for item in bindings}
    for name in ("generation", "cursor", "reset"):
        if actual is None or name not in actual:
            return Finding("unresolved", position, name)
        if actual[name] != expected[name]["value"]["name"]:
            return Finding("mismatch", position, name)
    return None


def verify(recording: Recording, identity: Identity, schedule: Schedule) -> Finding:
    if recording.identity != identity:
        return Finding("mismatch", 0, "identity")
    difference = durable_difference(recording.initial, schedule["initial"], 0)
    if difference is not None:
        return difference
    previous_pid = recording.initial_pid

    for position, (sample, step) in enumerate(
        zip(recording.steps, schedule["steps"], strict=False), 1
    ):
        reply = sample.reply
        partial_reply = reply is None or (
            isinstance(reply, tuple)
            and (not reply or (reply[0] == "event" and len(reply) < 3) or reply == ("ack",))
        )
        action = action_of(sample)
        if action is None:
            if sample.command == ("next",):
                return Finding("unresolved" if partial_reply else "mismatch", position, "reply")
            match sample.command:
                case ("confirm", generation, event) if (
                    type(generation) is int
                    and type(event) is int
                    and generation in (0, 1)
                    and event in (1, 2)
                ):
                    return Finding("mismatch", position, "command")
                case _:
                    return Finding("unresolved", position, "command")
        if action != step["action"]:
            return Finding("mismatch", position, "command")
        if sample.pid is None or previous_pid is None:
            return Finding("unresolved", position, "process")
        if (sample.pid != previous_pid) != (action == "restart") or sample.exitcode != (
            -signal.SIGKILL if action == "crash" else None
        ):
            return Finding("mismatch", position, "process")
        previous_pid = sample.pid
        difference = durable_difference(sample.durable, step["state"], position)
        if difference is not None:
            return difference
        if partial_reply:
            return Finding("unresolved", position, "reply")
        if sample.command[0] == "confirm":
            last_ack = next(item for item in step["state"] if item["name"] == "lastAck")
            expected_ack = (
                "rejected" if last_ack["value"]["value"]["name"] == "Rejected" else "accepted"
            )
            if sample.reply != ("ack", expected_ack):
                return Finding("mismatch", position, "acknowledgment")
        elif action in REPLIES and sample.reply != REPLIES[action]:
            return Finding("mismatch", position, "reply")

    steps = len(schedule["steps"])
    if len(recording.steps) < steps:
        return Finding("unresolved", len(recording.steps) + 1, "missing_step")
    if len(recording.steps) > steps:
        return Finding("mismatch", steps + 1, "extra_step")
    if recording.end is None:
        return Finding("unresolved", steps + 1, "end")
    if recording.end != ("end",):
        return Finding("mismatch", steps + 1, "end")
    return Finding("matched", steps)

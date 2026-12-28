"""Record caller inputs and independent SQLite observations before model comparison."""

import os
import sys
import tempfile
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Literal, cast

import receiver
from inbox_records import Disposition, ReceiverTarget, SplitDisposition, Storage
from plan import IDS, require
from run import DEADLINE, Worker
from split_run import observed_storage

CommandName = Literal["submit", "deliver", "record_marker", "crash", "recover"]
Variant = Literal["durable", "split", "volatile"]
Phase = Literal["Running", "Down", "Restarted"]


@dataclass(frozen=True)
class Command:
    name: CommandName
    request: str | None = None


@dataclass(frozen=True)
class Observation:
    phase: Phase
    application_rows: dict[str, int]
    markers: list[str]
    reply: SplitDisposition | None = None


@dataclass(frozen=True)
class Checkpoint:
    command: Command
    observed: Observation
    generation: int
    pid: int | None
    exit_code: int | None


@dataclass(frozen=True)
class Recording:
    receiver: Variant
    schedule: tuple[Command, ...]
    initial: Observation | None
    initial_pid: int | None
    checkpoints: tuple[Checkpoint, ...]
    interruption: str | None
    interrupted_reply: SplitDisposition | None = None


def parked_reply(message: object, request: str) -> Disposition:
    if (
        isinstance(message, tuple)
        and len(message) == 3
        and message[:2] == ("parked", request)
        and message[2] in ("applied", "deduplicated")
    ):
        return cast("Disposition", message[2])
    raise ValueError(f"unexpected parked response: {message!r}")


def delivery_reply(worker: Worker, request: str) -> SplitDisposition:
    worker.pipe.send(("deliver", request))
    message = worker.message()
    if message == ("effect_committed", request):
        return "effect_committed"
    return parked_reply(message, request)


def record(
    schedule: Sequence[Command],
    variant: Variant,
    target: ReceiverTarget = receiver.serve,
    deadline: float = DEADLINE,
    *,
    observe: Callable[[Path], Storage] | None = None,
) -> Recording:
    require(os.name == "posix", "requires confirmed SIGKILL")
    for command in schedule:
        if command.name in {"submit", "deliver", "record_marker"}:
            require(command.request in IDS, "expected a known request identity")
        else:
            require(command.request is None, "unexpected request identity")
    checkpoints: list[Checkpoint] = []
    interruption = None
    initial = None
    reply = None
    read_storage = observed_storage if observe is None else observe
    with tempfile.TemporaryDirectory(prefix="inbox-recording-") as directory:
        path = Path(directory) / "inbox.sqlite"
        worker = Worker(path, variant, target=target, deadline=deadline)
        initial_pid = worker.process.pid
        generation = 1
        barrier: SplitDisposition | None = None
        pending: str | None = None
        try:
            initial = Observation("Running", **read_storage(path))
            for command in schedule:
                reply = None
                if command.name == "deliver":
                    require(
                        not worker.killed and pending is None, "delivery outside a ready boundary"
                    )
                    if barrier is not None:
                        worker.pipe.send(("discard",))
                    reply = barrier = delivery_reply(worker, cast("str", command.request))
                    if reply == "effect_committed":
                        pending = command.request
                elif command.name == "record_marker":
                    require(
                        pending is not None and pending == command.request, "no matching effect"
                    )
                    worker.pipe.send(("record_marker",))
                    reply = barrier = parked_reply(worker.message(), cast("str", command.request))
                    pending = None
                elif command.name == "crash":
                    require(generation == 1, "only one crash is supported")
                    worker.crash()
                    barrier = pending = None
                elif command.name == "recover":
                    require(worker.killed, "restart without confirmed death")
                    pid = worker.process.pid
                    prior = worker
                    worker = None
                    prior.close()
                    worker = Worker(path, variant, target=target, deadline=deadline)
                    require(worker.process.pid != pid, "restart reused the process identity")
                    generation += 1
                if worker.killed:
                    phase: Phase = "Down"
                else:
                    require(worker.process.is_alive(), "receiver died outside the crash command")
                    worker.check_quiet()
                    phase = "Running" if generation == 1 else "Restarted"
                checkpoints.append(
                    Checkpoint(
                        command,
                        Observation(phase, **read_storage(path), reply=reply),
                        generation,
                        worker.process.pid,
                        worker.process.exitcode if worker.killed else None,
                    )
                )
        except TimeoutError as error:
            interruption = str(error)
        finally:
            if worker is not None:
                if interruption is None and sys.exception() is None:
                    worker.close()
                else:
                    worker.abort()
    return Recording(
        variant,
        tuple(schedule),
        initial,
        initial_pid,
        tuple(checkpoints),
        interruption,
        reply if interruption is not None else None,
    )

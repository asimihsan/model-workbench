"""Types for the Durable Inbox receiver and its JSON checkpoint evidence."""

from collections.abc import Callable
from multiprocessing.connection import Connection
from pathlib import Path
from typing import Any, Literal, TypedDict

JsonObject = dict[str, Any]
ReceiverTarget = Callable[[Path, str, Connection], None]
Disposition = Literal["applied", "deduplicated"]
SplitDisposition = Disposition | Literal["effect_committed"]
Outcome = Literal["matched", "mismatch"]


class Provenance(TypedDict):
    producer_revision: str
    producer_sha256: str
    handoff_sha256: str


class Observation(TypedDict):
    phase: str
    application_rows: dict[str, int]
    disposition: Disposition | None


class Checkpoint(TypedDict):
    step: int
    model_action: str
    request: str | None
    generation: int
    receiver_pid: int | None
    exit_code: int | None
    expected: Observation
    observed: Observation


class CaseResult(TypedDict):
    variant: str
    status: Outcome
    step: int | None
    last_matching_step: int | None
    history: list[Checkpoint]


class SameConnection(TypedDict):
    matched: bool
    first: Disposition
    retry: Disposition
    first_rows: dict[str, int]
    retry_rows: dict[str, int]


class ControlledResult(CaseResult):
    same_connection: SameConnection


class Storage(TypedDict):
    application_rows: dict[str, int]
    markers: list[str]


class SplitObservation(Storage):
    phase: str
    disposition: SplitDisposition | None


class SplitCheckpoint(TypedDict):
    step: int
    action: str
    request: str | None
    generation: int
    receiver_pid: int | None
    exit_code: int | None
    before_marker: Storage | None
    expected: SplitObservation
    observed: SplitObservation


class SplitResult(TypedDict):
    variant: str
    status: Outcome
    step: int | None
    history: list[SplitCheckpoint]


class ScheduledResult(SplitResult):
    schedule_origin: str

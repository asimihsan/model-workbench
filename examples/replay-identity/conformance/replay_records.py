"""Types for the replay identity schedule and SQLite observation receipts."""

from collections.abc import Sequence
from typing import Any, Literal, TypedDict

JsonObject = dict[str, Any]
StateValue = str | bool
RawBindings = list[JsonObject]
Oracle = Sequence[tuple[str, dict[str, StateValue]]]
Event = tuple[int, int]


class ScheduleStep(TypedDict):
    action: str
    state: RawBindings


class Schedule(TypedDict):
    initial: RawBindings
    steps: list[ScheduleStep]


class ScheduleReceipt(TypedDict):
    scenario: str
    property: str
    verdict: str
    trace: JsonObject
    trace_file: str
    replay_work: str
    schedule: Schedule


class ModelReceipt(TypedDict):
    schema: str
    engine: JsonObject
    source_sha256: str
    bound_safety: JsonObject
    cases: list[ScheduleReceipt]


class StoredState(TypedDict):
    generation: str
    cursor: str
    reset: str


class ObservedState(StoredState):
    process: str
    sent: str
    oldAckPending: bool
    recovered: bool
    earlyStale: bool
    lastAck: str


class Acknowledgment(TypedDict):
    generation: str
    position: str
    disposition: Literal["accepted", "rejected"]


class Observation(TypedDict):
    position: int
    action: str | None
    pid: int | None
    exitcode: int | None
    acknowledgment: Acknowledgment | None
    expected: dict[str, StateValue]
    observed: ObservedState


class Execution(TypedDict):
    variant: str
    matched: bool
    history: list[Observation]
    next_after_case: object


class Comparison(TypedDict):
    schema: str
    revision: str
    source_sha256: str
    model_case_sha256: str
    sqlite_version: str
    bound: Execution
    unbound: Execution
    first_policy_difference: int | None

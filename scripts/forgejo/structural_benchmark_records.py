"""JSON records exchanged by the bounded structural benchmark commands."""

from typing import Any, Literal, NotRequired, TypedDict

# Nested CLI evidence is retained in its original versioned wire format.
type JsonObject = dict[str, Any]
type MetricName = Literal["wall_seconds", "cpu_seconds", "child_high_water_rss_kib"]


class PaxosSample(TypedDict):
    index: int
    mode: str
    limit: int
    exit_code: int
    verdict: str
    work: JsonObject
    evidence_basis: str | None
    wall_seconds: float
    cpu_seconds: float
    child_high_water_rss_kib: int
    named_membership_masks: list[int] | None


class PhaseSample(TypedDict):
    parse: int
    owned_check: int
    phases: dict[str, int | None]


class EnumerationEffort(TypedDict, total=False):
    prefix_work: int
    next_cursor: JsonObject | None
    solves: int
    blocking_literals: int


class EnumerationSample(TypedDict):
    prefix_work: NotRequired[int]
    next_cursor: NotRequired[JsonObject | None]
    mode: str
    status: str
    solves: NotRequired[int]
    blocking_literals: NotRequired[int]
    work: dict[str, int]
    work_limit: int
    masks: list[list[int]]
    last: JsonObject | None
    wall_seconds: float
    cpu_seconds: float
    child_high_water_rss_kib: int

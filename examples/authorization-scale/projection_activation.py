# SPDX-License-Identifier: MPL-2.0
"""Independent execution evidence for the fixed index-and-cache control."""

from collections.abc import Mapping

from compare_safety_batch import decimal

INDEX_CACHE_SCOPE = "index-cache-control"


def verify_index_cache_control(
    report: Mapping[str, object], *, cached: bool, keys: int, ordinals: int
) -> None:
    # The queue contains one allowed record. Each of the two flag states
    # has one delivery candidate and an empty reject group. Only the reject
    # group can be reused, and its key retains one queue ordinal.
    reuse = cached and keys > 0 and ordinals > 0
    bindings = {
        "requested": "membership",
        "planned_actions": {"enumerate": "0", "prefix": "0", "membership": "2"},
        "started_groups": {"enumerate": "0", "prefix": "0", "membership": "3" if reuse else "4"},
    }
    if (report.get("binding_candidates"), report.get("prefix_rejections")) != ("2", "0"):
        raise ValueError("positive membership control changed the independently counted bindings")
    if report.get("binding_execution") != bindings:
        raise ValueError("positive membership control did not activate the expected index groups")

    if not cached:
        if "cache_execution" in report:
            raise ValueError("uncached membership control reported a cache plan")
        return
    execution = {
        "requested": "empty_groups",
        "availability": {
            "status": "ready",
            "eligible_actions": "2",
            "retention_disabled": keys == 0,
        },
        "retention_limited_groups": "2" if keys > 0 and ordinals == 0 else "0",
    }
    raw_execution = report.get("cache_execution")
    availability = raw_execution.get("availability") if isinstance(raw_execution, dict) else None
    if (
        raw_execution != execution
        or not isinstance(availability, dict)
        or availability.get("retention_disabled") is not (keys == 0)
    ):
        raise ValueError("positive membership control changed cache availability or retention")

    # Queue read, singleton visit, and both field comparisons.
    stats = report.get("empty_cache")
    if not isinstance(stats, dict) or (
        stats.get("hits"),
        stats.get("retained_keys"),
        stats.get("retained_ordinals"),
        stats.get("charged_work"),
    ) != (("1", "1", "1", "4") if reuse else ("0", "0", "0", "0")):
        raise ValueError("positive membership control did not exercise the expected cache reuse")


def verify_indexed_pair_activity(
    report: Mapping[str, object], *, states: int, indexed_actions: int, actions: int, cached: bool
) -> None:
    """Check membership activity on a completed paired authorization workload."""
    execution = report.get("binding_execution")
    if not isinstance(execution, dict) or execution.get("requested") != "membership":
        raise ValueError("completed indexed comparison lacks binding execution evidence")

    def counters(field: str) -> tuple[int, int, int]:
        counts = execution.get(field)
        if not isinstance(counts, dict) or set(counts) != {"enumerate", "prefix", "membership"}:
            raise ValueError("expected exact binding strategy counters")
        return (
            decimal(counts["enumerate"]),
            decimal(counts["prefix"]),
            decimal(counts["membership"]),
        )

    planned = counters("planned_actions")
    started = counters("started_groups")
    hits = 0
    if cached:
        cache = report.get("empty_cache")
        if not isinstance(cache, dict):
            raise ValueError("completed indexed comparison lacks cache hit evidence")
        hits = decimal(cache.get("hits"))
    if (
        sum(planned) != actions
        or planned[2] != indexed_actions
        or sum(started) + hits != states * actions
        or any(start > states * plan for start, plan in zip(started, planned, strict=True))
        or started[2] < indexed_actions
    ):
        raise ValueError("indexed comparison disagrees with the independent action inventory")

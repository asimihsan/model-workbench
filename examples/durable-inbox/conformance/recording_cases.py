"""Run independent pre-ACK schedules and retain the SQLite observations and comparisons."""

import argparse
import json
import sqlite3
import sys
from dataclasses import asdict
from pathlib import Path

import receiver
import record_inbox
import recorded_policy
import run
import split_run
from inbox_records import Storage
from plan import SAFE_SCOPE, sha256
from record_inbox import Command, Recording
from recorded_policy import Comparison, Policy

SOURCE = Path(__file__).resolve().parents[1] / "durable_inbox.model"
FIRST = (Command("submit", "First"), Command("deliver", "First"))
RESTART = (Command("crash"), Command("recover"))
RETRY = (Command("deliver", "First"),)
SECOND = (Command("submit", "Second"), Command("deliver", "Second"))
CRASH_AND_RETRY = FIRST + RESTART + RETRY
RETRY_BEFORE_AND_AFTER_CRASH = FIRST + RETRY + RESTART + RETRY
READ_TIMEOUT = "injected SQLite observation timeout after delivery"
COMMIT_BEFORE_CRASH = (
    *FIRST,
    Command("record_marker", "First"),
    *RETRY,
    *RESTART,
    *RETRY,
    *SECOND,
    Command("record_marker", "Second"),
)
ALTERNATIVE_ORDER = SECOND + FIRST + RESTART + RETRY


def record_read_timeout() -> Recording:
    reads = 0

    def observe(path: Path) -> Storage:
        nonlocal reads
        reads += 1
        if reads == 3:
            # The receiver already responded to delivery. Interrupt the read,
            # leaving no complete destination observation for that command.
            raise TimeoutError(READ_TIMEOUT)
        return split_run.observed_storage(path)

    return record_inbox.record(CRASH_AND_RETRY, "durable", observe=observe)


def evidence(revision: str) -> tuple[dict[str, object], int]:
    split = record_inbox.record(CRASH_AND_RETRY, "split")
    atomic = record_inbox.record(CRASH_AND_RETRY + SECOND, "durable")
    committed = record_inbox.record(COMMIT_BEFORE_CRASH, "split")
    reordered = record_inbox.record(ALTERNATIVE_ORDER, "durable")
    volatile = record_inbox.record(RETRY_BEFORE_AND_AFTER_CRASH, "volatile")
    timed_out = record_read_timeout()
    cases: tuple[tuple[str, Recording, Policy], ...] = (
        ("split_schedule", split, "Split"),
        ("same_split_recording_against_atomic", split, "Safe"),
        ("atomic", atomic, "Safe"),
        ("commit_before_crash", committed, "Split"),
        ("second_request_first", reordered, "Safe"),
        ("volatile_after_restart", volatile, "Safe"),
        ("observation_timeout", timed_out, "Safe"),
    )
    comparisons: list[Comparison] = []
    for _, recording, scenario in cases:
        comparisons.append(recorded_policy.compare(recording, scenario, SOURCE))
    expected = [
        ("matched", None),
        ("mismatch", 2),
        ("matched", None),
        ("matched", None),
        ("matched", None),
        ("mismatch", 2),
        ("unresolved", None),
    ]
    actual = [(result.status, result.step) for result in comparisons]
    failed = any(
        result[0] != "unresolved" and result != want
        for result, want in zip(actual, expected, strict=True)
    )
    atomic_comparison = comparisons[1]
    if atomic_comparison.status == "mismatch":
        failed |= atomic_comparison.differences != ("markers", "reply")
    if comparisons[3].status == "matched":
        failed |= committed.checkpoints[-1].observed.application_rows != {"First": 1, "Second": 1}
    if comparisons[5].status == "mismatch":
        failed |= comparisons[5].differences != ("markers",)
        if volatile.interruption is None:
            failed |= [
                (
                    volatile.checkpoints[index].observed.reply,
                    volatile.checkpoints[index].observed.application_rows,
                )
                for index in (2, 5)
            ] != [("deduplicated", {"First": 1}), ("applied", {"First": 2})]
    confirmed_timeout = (
        timed_out.interruption == READ_TIMEOUT
        and timed_out.interrupted_reply == "applied"
        and len(timed_out.checkpoints) == 1
        and comparisons[6].reason == "incomplete_recording"
    )
    if timed_out.interruption is None or timed_out.interruption == READ_TIMEOUT:
        failed |= not confirmed_timeout
    unresolved = (
        any(
            result.status == "unresolved" or recording.interruption is not None
            for (_, recording, _), result in zip(cases[:-1], comparisons[:-1], strict=True)
        )
        or not confirmed_timeout
    )
    if failed:
        status, code = "unexpected_result", 1
    elif unresolved:
        status, code = "unresolved", 3
    else:
        status, code = "controls_confirmed", 0
    sources = (
        Path(__file__),
        Path(receiver.__file__),
        Path(record_inbox.__file__),
        Path(recorded_policy.__file__),
        Path(run.__file__),
        Path(split_run.__file__),
    )
    return {
        "status": status,
        "source_sha256": sha256(SOURCE),
        "scope": SAFE_SCOPE,
        "comparison_basis": "bounded_pre_ack_policy_reference",
        "checkout_revision": revision,
        "sqlite": sqlite3.sqlite_version,
        "python": sys.version.split()[0],
        "implementation_and_mapping_sha256": {path.name: sha256(path) for path in sources},
        "cases": [
            {"name": name, "recording": asdict(recording), "comparison": asdict(comparison)}
            for (name, recording, _), comparison in zip(cases, comparisons, strict=True)
        ],
    }, code


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    try:
        report, code = evidence(args.revision)
    except TimeoutError as error:
        report = {"status": "unresolved", "reason": str(error)}
        code = 3
    except (EOFError, OSError, RuntimeError, ValueError, sqlite3.Error) as error:
        report = {"status": "error", "reason": str(error)}
        code = 2
    print(json.dumps(report, indent=2))
    return code


if __name__ == "__main__":
    sys.exit(main())

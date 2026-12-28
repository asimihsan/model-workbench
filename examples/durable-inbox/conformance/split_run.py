"""Compare joint and split SQLite commits across a controlled process death."""

import argparse
import json
import os
import signal
import sqlite3
import subprocess
import sys
import tempfile
from collections.abc import Sequence
from contextlib import closing
from pathlib import Path
from typing import Literal, cast

import plan
import receiver
import split_plan
from inbox_records import (
    ReceiverTarget,
    ScheduledResult,
    SplitCheckpoint,
    SplitDisposition,
    SplitObservation,
    SplitResult,
    Storage,
)
from plan import IDS, Row, require, sha256
from run import DEADLINE, Worker

EXPECTED_DISPOSITION: dict[str, SplitDisposition] = {
    "apply": "effect_committed",
    "commit": "applied",
    "duplicate": "deduplicated",
}


def observed_storage(path: Path) -> Storage:
    uri = path.resolve().as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True, isolation_level=None, timeout=2)) as db:
        db.execute("BEGIN")
        durable_inbox = db.execute(
            "SELECT 1 FROM main.sqlite_schema WHERE type = 'table' AND name = 'inbox'"
        ).fetchone()
        return {
            "application_rows": dict(
                db.execute("SELECT request, count(*) FROM effects GROUP BY request")
            ),
            "markers": (
                [row[0] for row in db.execute("SELECT id FROM main.inbox ORDER BY id")]
                if durable_inbox
                else []
            ),
        }


def park_after_effect(worker: Worker, path: Path, request: str, count: int) -> Storage:
    worker.pipe.send(("deliver", request))
    require(worker.message() == ("effect_committed", request), "wrong split effect barrier")
    worker.check_quiet()
    storage = observed_storage(path)
    require(
        storage == {"application_rows": {request: count}, "markers": []},
        "effect barrier lacks the expected committed rows or already has a marker",
    )
    return storage


def persist_marker(worker: Worker, request: str) -> None:
    worker.pipe.send(("record_marker",))
    require(worker.message() == ("parked", request, "applied"), "wrong marker commit barrier")
    worker.check_quiet()


def execute(
    rows: Sequence[Row],
    variant: str,
    *,
    target: ReceiverTarget = receiver.serve,
    deadline: float = DEADLINE,
) -> SplitResult:
    require(os.name == "posix", "requires Linux or macOS for the SIGKILL contract")
    require(variant in {"atomic", "split", "marker_committed"}, "unknown split comparison variant")
    if variant == "split":
        split_plan.validate(rows)
    else:
        plan.validate(rows)
    history: list[SplitCheckpoint] = []
    with tempfile.TemporaryDirectory(prefix="inbox-effect-before-marker-") as directory:
        path = Path(directory) / "inbox.sqlite"
        target_variant = "durable" if variant == "atomic" else "split"
        worker = Worker(path, target_variant, target=target, deadline=deadline)
        generation = 1
        try:
            for i, row in enumerate(rows):
                disposition = None
                before_marker = None
                counts = {name: count for name, count in zip(IDS, row.counts, strict=True) if count}
                # Both preflight validators require a request on each delivery action.
                request = cast("str", row.identity)
                if row.action == "apply":
                    before_marker = park_after_effect(worker, path, request, counts[request])
                    disposition = "effect_committed"
                elif row.action == "commit" and variant == "marker_committed":
                    before_marker = park_after_effect(worker, path, request, 1)
                    persist_marker(worker, request)
                    disposition = "applied"
                elif row.action in {"commit", "duplicate"}:
                    disposition = worker.deliver(request)
                elif row.action == "crash":
                    worker.crash()
                elif row.action == "recover":
                    require(
                        worker.killed and worker.process.exitcode == -signal.SIGKILL,
                        "restart without confirmed death",
                    )
                    pid = worker.process.pid
                    prior = worker
                    worker = None
                    prior.close()
                    worker = Worker(path, target_variant, target=target, deadline=deadline)
                    require(worker.process.pid != pid, "restart must use a different PID")
                    generation += 1
                if worker.killed:
                    phase = "Down"
                else:
                    require(worker.process.is_alive(), "unexpected receiver death")
                    worker.check_quiet()
                    phase = "Running" if generation == 1 else "Restarted"

                markers = list(counts) if variant != "split" else []
                expected: SplitObservation = {
                    "phase": row.phase,
                    "application_rows": counts,
                    "markers": markers,
                    "disposition": EXPECTED_DISPOSITION.get(row.action),
                }
                observed: SplitObservation = {
                    "phase": phase,
                    **observed_storage(path),
                    "disposition": disposition,
                }
                history.append(
                    {
                        "step": i,
                        "action": row.action,
                        "request": row.identity,
                        "generation": generation,
                        "receiver_pid": worker.process.pid,
                        "exit_code": worker.process.exitcode if worker.killed else None,
                        "before_marker": before_marker,
                        "expected": expected,
                        "observed": observed,
                    }
                )
                if expected != observed:
                    return {"variant": variant, "status": "mismatch", "step": i, "history": history}
            return {"variant": variant, "status": "matched", "step": None, "history": history}
        finally:
            if worker is not None:
                if sys.exception() is None:
                    worker.close()
                else:
                    worker.abort()


def first_storage_difference(
    atomic: SplitResult, split: SplitResult, measure: Literal["markers", "application_rows"]
) -> int | None:
    return next(
        (
            left["step"]
            for left, right in zip(atomic["history"], split["history"], strict=False)
            if left["observed"][measure] != right["observed"][measure]
        ),
        None,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workbench", required=True, type=Path)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    results: list[ScheduledResult] = []
    report: dict[str, object] = {
        "sqlite": sqlite3.sqlite_version,
        "python": sys.version.split()[0],
        "runner_sha256": sha256(Path(__file__)),
        "receiver_sha256": sha256(Path(receiver.__file__)),
        "atomic_plan_sha256": sha256(Path(plan.__file__)),
        "split_plan_sha256": sha256(Path(split_plan.__file__)),
        "results": results,
    }
    try:
        atomic_rows, atomic_source = plan.load_plan(args.workbench, args.revision)
        split_rows, split_source = split_plan.load_plan(args.workbench, args.revision)
        require(
            atomic_source["producer_sha256"] == split_source["producer_sha256"],
            "native producer changed between schedules",
        )
        require(
            atomic_rows[1].identity == split_rows[1].identity,
            "paired schedules use different requests",
        )
        report.update(atomic_source=atomic_source, split_source=split_source)
        for rows, variant, schedule_origin in (
            (atomic_rows, "atomic", "native_replay"),
            (split_rows, "split", "native_replay"),
            (atomic_rows, "marker_committed", "implementation_control"),
        ):
            results.append({**execute(rows, variant), "schedule_origin": schedule_origin})
        atomic, split, _ = results
        marker = first_storage_difference(atomic, split, "markers")
        effect = first_storage_difference(atomic, split, "application_rows")
        report["first_policy_difference"] = {"markers": marker, "application_rows": effect}
        matched = all(result["status"] == "matched" for result in results)
        ok = matched and (marker, effect) == (2, 5)
        report["status"] = "controls_confirmed" if ok else "unexpected_result"
        code = 0 if ok else 1
    except (TimeoutError, subprocess.TimeoutExpired) as error:
        report.update(status="inconclusive", reason=str(error))
        code = 3
    except (
        OSError,
        EOFError,
        ValueError,
        KeyError,
        TypeError,
        RuntimeError,
        sqlite3.Error,
    ) as error:
        report.update(status="error", reason=f"{type(error).__name__}: {error}")
        code = 2
    print(json.dumps(report, indent=2))
    return code


if __name__ == "__main__":
    sys.exit(main())

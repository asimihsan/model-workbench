"""Run one controlled Durable Inbox case against a fresh SQLite receiver."""

import argparse
import json
import multiprocessing as mp
import os
import signal
import sqlite3
import subprocess
import sys
import tempfile
from collections.abc import Sequence
from contextlib import closing
from pathlib import Path
from typing import cast

import receiver
from inbox_records import (
    CaseResult,
    Checkpoint,
    ControlledResult,
    Disposition,
    Observation,
    ReceiverTarget,
    SameConnection,
)
from plan import IDS, Row, load_plan, require, sha256, validate

DEADLINE = 5.0
EXPECTED_DISPOSITION: dict[str, Disposition] = {
    "commit": "applied",
    "duplicate": "deduplicated",
}


def counts_at(path: Path) -> dict[str, int]:
    # New connection per observation. Count every row, including unexpected IDs.
    uri = path.resolve().as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True, isolation_level=None, timeout=2)) as reader:
        return dict[str, int](
            reader.execute("SELECT request, count(*) FROM effects GROUP BY request")
        )


class Worker:
    def __init__(
        self,
        path: Path,
        variant: str,
        *,
        target: ReceiverTarget = receiver.serve,
        deadline: float = DEADLINE,
    ) -> None:
        self.deadline = deadline
        self.killed = False
        ctx = mp.get_context("spawn")
        self.pipe, remote = ctx.Pipe()
        self.process = ctx.Process(target=target, args=(path, variant, remote))
        try:
            try:
                self.process.start()
            finally:
                remote.close()
            require(self.message() == ("ready",), "receiver did not start")
        except BaseException:
            self.abort()
            raise

    def message(self) -> object:
        if not self.pipe.poll(self.deadline):
            raise TimeoutError("receiver barrier timed out")
        return self.pipe.recv()

    def check_quiet(self, *, allow_eof: bool = False) -> None:
        if not self.pipe.poll(0):
            return
        try:
            message = self.pipe.recv()
        except EOFError:
            if allow_eof:
                return
            raise RuntimeError("receiver closed its channel early") from None
        raise ValueError(f"unexpected output outside the barrier: {message!r}")

    def deliver(self, request: str) -> Disposition:
        self.pipe.send(("deliver", request))
        msg = self.message()
        if not isinstance(msg, tuple) or len(msg) != 3 or msg[:2] != ("parked", request):
            raise ValueError(f"missing barrier: {msg!r}")
        require(msg[2] in {"applied", "deduplicated"}, "bad outcome")
        return cast("Disposition", msg[2])

    def crash(self) -> None:
        require(self.process.is_alive(), "worker already dead")
        self.check_quiet()
        self.process.kill()
        self.process.join(self.deadline)
        if self.process.is_alive():
            raise TimeoutError("death not confirmed before deadline")
        require(self.process.exitcode == -signal.SIGKILL, "missing confirmed SIGKILL")
        self.killed = True
        self.check_quiet(allow_eof=True)

    def abort(self) -> None:
        try:
            if self.process.is_alive():
                self.process.kill()
                self.process.join(self.deadline)
        finally:
            self.pipe.close()
            if not self.process.is_alive():
                self.process.close()

    def close(self) -> None:
        try:
            if self.process.is_alive():
                self.check_quiet()
                self.pipe.send(("stop",))
                self.process.join(self.deadline)
                if self.process.is_alive():
                    raise TimeoutError("teardown deadline exceeded")
                require(self.process.exitcode == 0, "abnormal teardown")
            else:
                require(
                    self.killed and self.process.exitcode == -signal.SIGKILL,
                    "receiver exited before teardown",
                )
            self.check_quiet(allow_eof=True)
        finally:
            self.abort()


def same_connection(variant: str) -> SameConnection:
    with tempfile.TemporaryDirectory(prefix="inbox-same-connection-") as directory:
        path = Path(directory) / "inbox.sqlite"
        worker = Worker(path, variant)
        try:
            first = worker.deliver("First")
            before = counts_at(path)
            worker.check_quiet()
            worker.pipe.send(("discard",))
            retry = worker.deliver("First")
            after = counts_at(path)
            worker.check_quiet()
            return {
                "matched": first == "applied"
                and retry == "deduplicated"
                and before == after == {"First": 1},
                "first": first,
                "retry": retry,
                "first_rows": before,
                "retry_rows": after,
            }
        finally:
            if sys.exception() is None:
                worker.close()
            else:
                worker.abort()


def execute(rows: Sequence[Row], variant: str) -> CaseResult:
    require(os.name == "posix", "requires Linux or macOS for the SIGKILL contract")
    validate(rows)
    history: list[Checkpoint] = []
    with tempfile.TemporaryDirectory(prefix="inbox-case-") as directory:
        path = Path(directory) / "inbox.sqlite"
        worker = Worker(path, variant)
        generation = 1
        queued = None
        try:
            for i, row in enumerate(rows):
                disposition: Disposition | None = None
                if row.action == "submit":
                    queued = row.identity
                elif row.action in ("commit", "duplicate"):
                    if queued is None or queued != row.identity:
                        raise ValueError("wrong delivery")
                    disposition = worker.deliver(queued)
                elif row.action == "crash":
                    worker.crash()
                elif row.action == "recover":
                    require(
                        worker.killed and worker.process.exitcode == -signal.SIGKILL,
                        "restart without confirmed death",
                    )
                    old_worker = worker
                    worker = None
                    old_worker.close()
                    worker = Worker(path, variant)
                    generation += 1
                if row.action == "crash":
                    phase = "Down"
                else:
                    require(worker.process.is_alive(), "unexpected receiver death")
                    worker.check_quiet()
                    phase = "Running" if generation == 1 else "Restarted"
                raw = counts_at(path)
                expected = {key: n for key, n in zip(IDS, row.counts, strict=True) if n}
                want: Observation = {
                    "phase": row.phase,
                    "application_rows": expected,
                    "disposition": EXPECTED_DISPOSITION.get(row.action),
                }
                got: Observation = {
                    "phase": phase,
                    "application_rows": raw,
                    "disposition": disposition,
                }
                history.append(
                    {
                        "step": i,
                        "model_action": row.action,
                        "request": row.identity,
                        "generation": generation,
                        "receiver_pid": worker.process.pid,
                        "exit_code": worker.process.exitcode if phase == "Down" else None,
                        "expected": want,
                        "observed": got,
                    }
                )
                if want != got:
                    return {
                        "variant": variant,
                        "status": "mismatch",
                        "step": i,
                        "last_matching_step": i - 1 if i else None,
                        "history": history,
                    }
            return {
                "variant": variant,
                "status": "matched",
                "step": None,
                "last_matching_step": len(history) - 1,
                "history": history,
            }
        finally:
            if worker is not None:
                if sys.exception() is None:
                    worker.close()
                else:
                    worker.abort()


def correct_control(result: CaseResult) -> bool:
    if result["status"] != "mismatch" or result["step"] != 5:
        return False
    last = result["history"][-1]
    return (
        last["observed"]["application_rows"] == {"First": 2}
        and last["observed"]["disposition"] == "applied"
        and last["expected"]["application_rows"] == {"First": 1}
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--workbench",
        required=True,
        type=Path,
        metavar="INBOX_CASE",
        help="Trusted compiled Rust inbox_case example",
    )
    parser.add_argument("--revision", required=True, help="Full revision used to build inbox_case")
    parser.add_argument("--target", choices=("both", "durable", "volatile"), default="both")
    args = parser.parse_args()
    results: list[ControlledResult] = []
    report: dict[str, object] = {
        "target": args.target,
        "sqlite": sqlite3.sqlite_version,
        "receiver_sha256": sha256(Path(receiver.__file__)),
        "runner_sha256": sha256(Path(__file__)),
        "plan_sha256": sha256(Path(__file__).with_name("plan.py")),
        "python": sys.version.split()[0],
        "results": results,
    }
    try:
        rows, source_info = load_plan(args.workbench, args.revision)
        report.update(source_info)
        variants = ("durable", "volatile") if args.target == "both" else (args.target,)
        for variant in variants:
            control = same_connection(variant)
            results.append({**execute(rows, variant), "same_connection": control})
        if args.target == "both":
            ok = (
                all(result["same_connection"]["matched"] for result in results)
                and results[0]["status"] == "matched"
                and correct_control(results[1])
            )
            report["status"] = "controls_confirmed" if ok else "unexpected_result"
        else:
            ok = results[0]["status"] == "matched" and results[0]["same_connection"]["matched"]
            report["status"] = "matched" if ok else "mismatch"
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

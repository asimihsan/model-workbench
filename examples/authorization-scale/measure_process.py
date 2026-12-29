# SPDX-License-Identifier: MPL-2.0
"""Measure a single Linux child process and bound wall time and sampled RSS."""

import math
import os
import select
import signal
import subprocess
import time
from collections.abc import Callable, Sequence
from contextlib import suppress
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Measurement:
    exit_code: int
    limit: str | None
    wall_seconds: float
    user_seconds: float
    system_seconds: float
    peak_rss_kib: int
    sampled_child_peak_kib: int | None
    supervisor_rss_kib: int


def rss_field(pid: int, field: str) -> int:
    try:
        contents = Path(f"/proc/{pid}/status").read_text()
    except FileNotFoundError, ProcessLookupError:
        return 0
    for line in contents.splitlines():
        if line.startswith(field + ":"):
            return int(line.split()[1])
    return 0


def run_process(
    command: Sequence[str | Path],
    directory: Path,
    stdout: Path,
    stderr: Path,
    seconds: float,
    rss_kib: int | None = None,
    *,
    observe_stdout: Callable[[float], None] | None = None,
) -> Measurement:
    supervisor_rss = rss_field(os.getpid(), "VmRSS")
    if rss_kib is not None and rss_kib <= supervisor_rss:
        raise ValueError("RSS limit must be above the supervisor's resident footprint")
    sampled_peak = 0
    start = time.monotonic()
    limit = None
    with (
        stdout.open("wb") as output,
        stderr.open("wb") as errors,
        subprocess.Popen(
            command,
            cwd=directory,
            stdout=output,
            stderr=errors,
            start_new_session=True,
        ) as process,
    ):
        try:
            pidfd = os.pidfd_open(process.pid)
            try:
                poller = select.poll()
                poller.register(pidfd, select.POLLIN)
                while True:
                    elapsed = time.monotonic() - start
                    remaining = seconds - elapsed
                    if observe_stdout is not None:
                        observe_stdout(elapsed)
                    sampled_peak = max(sampled_peak, rss_field(process.pid, "VmHWM"))
                    if remaining <= 0:
                        limit = "wall_cutoff"
                    elif rss_kib is not None and sampled_peak > rss_kib:
                        limit = "rss_cutoff"
                    if limit is not None:
                        with suppress(ProcessLookupError):
                            os.killpg(process.pid, signal.SIGKILL)
                        break
                    interval = min(remaining, 0.01)
                    if poller.poll(math.ceil(interval * 1000)):
                        break
            finally:
                os.close(pidfd)
            _, status, usage = os.wait4(process.pid, 0)
        except BaseException:
            with suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGKILL)
            raise
        wall = time.monotonic() - start
        process.returncode = os.waitstatus_to_exitcode(status)
        if observe_stdout is not None:
            observe_stdout(wall)
        if limit is None:
            if wall > seconds:
                limit = "wall_cutoff"
            elif rss_kib is not None and usage.ru_maxrss > rss_kib:
                limit = "rss_inconclusive"
        return Measurement(
            process.returncode,
            limit,
            wall,
            usage.ru_utime,
            usage.ru_stime,
            usage.ru_maxrss,
            sampled_peak or None,
            supervisor_rss,
        )

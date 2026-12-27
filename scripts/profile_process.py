#!/usr/bin/env python3
"""Bounded cleanup for one owned profiler session and its copied workload."""

from __future__ import annotations

import os
import signal
import subprocess
import time
from contextlib import suppress
from dataclasses import dataclass
from pathlib import Path
from typing import Self


@dataclass(frozen=True)
class Process:
    pid: int
    parent: int
    started: str
    executable: str


def processes() -> dict[int, Process]:
    result = subprocess.run(
        ["ps", "-ww", "-axo", "pid=,ppid=,lstart=,comm="],
        capture_output=True,
        text=True,
        check=True,
        timeout=5,
    )
    found = {}
    for line in result.stdout.splitlines():
        fields = line.split(maxsplit=7)
        if len(fields) == 8:
            pid, parent = map(int, fields[:2])
            found[pid] = Process(pid, parent, " ".join(fields[2:7]), fields[7])
    return found


def executable_matches(process: Process, binary: Path) -> bool:
    # Linux ps comm is just a basename; procfs identifies the actual executable.
    proc_link = Path(f"/proc/{process.pid}/exe")
    if Path("/proc/self/exe").exists():
        with suppress(OSError):
            return proc_link.readlink() == binary
        return False
    return process.executable == str(binary)


class OwnedProcess:
    """Track PID birth identities; never sweep by basename or old PID alone."""

    def __init__(self, process: subprocess.Popen[bytes], binary: Path | None = None) -> None:
        self.process = process
        self.binary = binary.resolve() if binary else None
        self.known: dict[int, Process] = {}

    def refresh(self) -> dict[int, Process]:
        try:
            current = processes()
        except OSError, subprocess.SubprocessError:
            return {}
        roots = {
            pid
            for pid, old in self.known.items()
            if pid in current and current[pid].started == old.started
        }
        if self.process.pid not in self.known and self.process.poll() is None:
            roots.add(self.process.pid)
        while True:
            added = {pid for pid, item in current.items() if item.parent in roots} - roots
            if not added:
                break
            roots.update(added)
        for pid, item in current.items():
            if pid in roots or (self.binary and executable_matches(item, self.binary)):
                self.known[pid] = item
        return current

    def wait(self, timeout: float) -> int:
        deadline = time.monotonic() + timeout
        while True:
            self.refresh()
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise subprocess.TimeoutExpired(self.process.args, timeout)
            try:
                return self.process.wait(timeout=min(remaining, 0.25))
            except subprocess.TimeoutExpired:
                continue

    def cleanup(self) -> None:
        # A repeated Ctrl-C must not interrupt termination/reaping halfway through.
        previous = signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT})
        try:
            for action in (signal.SIGTERM, signal.SIGKILL):
                current = self.refresh()
                if self.process.poll() is None:
                    with suppress(ProcessLookupError):
                        if os.getpgid(self.process.pid) == self.process.pid:
                            os.killpg(self.process.pid, action)
                            if action == signal.SIGTERM:
                                os.killpg(self.process.pid, signal.SIGCONT)
                for pid, old in self.known.items():
                    item = current.get(pid)
                    if item is not None and item.started == old.started:
                        with suppress(ProcessLookupError):
                            os.kill(pid, action)
                            if action == signal.SIGTERM:
                                os.kill(pid, signal.SIGCONT)
                if action == signal.SIGTERM:
                    time.sleep(0.15)
        finally:
            try:
                # Also covers failed process-table probes; Popen owns this child.
                if self.process.poll() is None:
                    self.process.kill()
                self.process.wait(timeout=5)
            finally:
                signal.pthread_sigmask(signal.SIG_SETMASK, previous)

    def __enter__(self) -> Self:
        return self

    def __exit__(self, *_: object) -> None:
        self.cleanup()

"""Run a POSIX conformance adapter with a deadline for its process group."""

import os
import signal
import subprocess
import sys
from contextlib import suppress
from types import FrameType


def interrupt(_signum: int, _frame: FrameType | None) -> None:
    raise InterruptedError("conformance adapter interrupted")


def run(script: str, arguments: list[str], deadline: int) -> int:
    signal.signal(signal.SIGTERM, interrupt)
    child = subprocess.Popen([sys.executable, "-B", script, *arguments], start_new_session=True)
    try:
        return child.wait(timeout=deadline)
    except subprocess.TimeoutExpired, InterruptedError, KeyboardInterrupt:
        with suppress(ProcessLookupError):
            os.killpg(child.pid, signal.SIGKILL)
        with suppress(subprocess.TimeoutExpired):
            child.wait(timeout=5)
        print("conformance adapter stopped before it completed", file=sys.stderr)
        return 3


def main() -> int:
    if len(sys.argv) < 3 or not sys.argv[1].isascii() or not sys.argv[1].isdecimal():
        print("usage: run_conformance_process.py SECONDS SCRIPT [ARGS]", file=sys.stderr)
        return 2
    deadline = int(sys.argv[1])
    if not 1 <= deadline <= 600 or os.name != "posix":
        print("expected a bounded POSIX process invocation", file=sys.stderr)
        return 2
    return run(sys.argv[2], sys.argv[3:], deadline)


if __name__ == "__main__":
    sys.exit(main())

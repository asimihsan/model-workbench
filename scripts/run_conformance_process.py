"""Run a POSIX conformance adapter with a deadline for its process group."""

import os
import select
import selectors
import signal
import subprocess
import sys
import time
from contextlib import closing, suppress
from types import FrameType

CAPTURE_BYTES = 256 * 1024


class CaptureLimit(ValueError):
    """The adapter produced more output than a recording may hold."""


def remaining(end: float, child: subprocess.Popen[bytes]) -> float:
    left = end - time.monotonic()
    if left <= 0:
        raise subprocess.TimeoutExpired(child.args, 0)
    return left


def captured_output(child: subprocess.Popen[bytes], end: float) -> bytes:
    stream = child.stdout
    if stream is None:
        raise RuntimeError("the adapter has no capture pipe")
    result = bytearray()
    with stream, selectors.DefaultSelector() as selector:
        selector.register(stream, selectors.EVENT_READ)
        while selector.select(remaining(end, child)):
            block = os.read(stream.fileno(), min(16_384, CAPTURE_BYTES + 1 - len(result)))
            if not block:
                return bytes(result)
            result.extend(block)
            if len(result) > CAPTURE_BYTES:
                raise CaptureLimit("conformance adapter exceeded the capture byte limit")
    raise subprocess.TimeoutExpired(child.args, 0)


def kill_group(child: subprocess.Popen[bytes]) -> None:
    with suppress(ProcessLookupError):
        os.killpg(child.pid, signal.SIGKILL)


def await_adapter_exit(child: subprocess.Popen[bytes], end: float) -> None:
    if hasattr(os, "waitid") and hasattr(os, "WNOWAIT"):
        options = os.WEXITED | os.WNOHANG | os.WNOWAIT
        while True:
            delay = min(0.01, remaining(end, child))
            if os.waitid(os.P_PID, child.pid, options) is not None:
                return
            time.sleep(delay)
    # macOS exposes process-exit notification through kqueue.
    if sys.platform != "darwin":
        raise RuntimeError("bounded capture requires POSIX process-exit notification")
    with closing(select.kqueue()) as queue:
        event = select.kevent(
            child.pid,
            filter=select.KQ_FILTER_PROC,
            flags=select.KQ_EV_ADD | select.KQ_EV_ONESHOT,
            fflags=select.KQ_NOTE_EXIT,
        )
        try:
            ready = queue.control([event], 1, remaining(end, child))
        except ProcessLookupError:
            # Registration may race with exit. Only this supervisor can
            # wait on the child, whose PID remains reserved.
            return
        if not ready:
            raise subprocess.TimeoutExpired(child.args, 0)


def can_observe_exit() -> bool:
    return (hasattr(os, "waitid") and hasattr(os, "WNOWAIT")) or sys.platform == "darwin"


def stop(child: subprocess.Popen[bytes]) -> None:
    if child.returncode is not None:
        return
    kill_group(child)
    with suppress(subprocess.TimeoutExpired):
        child.wait(timeout=5)


def run(script: str, arguments: list[str], deadline: int, *, capture_stdout: bool = False) -> int:
    cancelled = False
    defer_interrupt = True

    def cancel(_signum: int, _frame: FrameType | None) -> None:
        nonlocal cancelled
        cancelled = True
        if not defer_interrupt:
            raise InterruptedError("conformance adapter interrupted")

    signal.signal(signal.SIGTERM, cancel)
    signal.signal(signal.SIGINT, cancel)
    # An ignored SIGCHLD disposition would auto-reap the adapter and
    # release its PID before we can clean up its process group.
    signal.signal(signal.SIGCHLD, signal.SIG_DFL)
    end = time.monotonic() + deadline
    child = subprocess.Popen(
        [sys.executable, "-B", script, *arguments],
        stdout=subprocess.PIPE if capture_stdout else None,
        start_new_session=True,
    )
    try:
        defer_interrupt = False
        if cancelled:
            raise InterruptedError("conformance adapter interrupted during launch")
        if capture_stdout:
            if sys.stdin is not None:
                os.close(sys.stdin.fileno())
            output = captured_output(child, end)
        else:
            output = None
        observe_exit = can_observe_exit()
        if observe_exit:
            await_adapter_exit(child, end)
        # The kernel releases the PID before Python stores the exit status.
        # Record interruptions across that gap and finish reaping first.
        defer_interrupt = True
        if observe_exit:
            kill_group(child)
        else:
            # Preserve streaming on POSIX hosts without exit notification.
            while child.returncode is None and not cancelled:
                delay = min(0.01, remaining(end, child))
                with suppress(subprocess.TimeoutExpired):
                    child.wait(timeout=delay)
        if not observe_exit and cancelled and child.returncode is None:
            raise InterruptedError("conformance adapter interrupted before reap")
        status = child.wait()
        defer_interrupt = False
        if cancelled:
            raise InterruptedError("conformance adapter interrupted during reap")
        if output is not None and status == 0:
            sys.stdout.buffer.write(output)
            sys.stdout.buffer.flush()
    except (subprocess.TimeoutExpired, InterruptedError, KeyboardInterrupt, CaptureLimit) as error:
        defer_interrupt = True
        stop(child)
        message = (
            str(error)
            if isinstance(error, CaptureLimit)
            else "conformance adapter stopped before it completed"
        )
        print(message, file=sys.stderr)
        return 3
    except BaseException:
        defer_interrupt = True
        stop(child)
        raise
    return status


def main() -> int:
    if len(sys.argv) < 3 or not sys.argv[1].isascii() or not sys.argv[1].isdecimal():
        print(
            "usage: run_conformance_process.py SECONDS [--capture-stdout] SCRIPT [ARGS]",
            file=sys.stderr,
        )
        return 2
    deadline = int(sys.argv[1])
    arguments = sys.argv[2:]
    capture_stdout = arguments[0] == "--capture-stdout"
    if capture_stdout:
        arguments = arguments[1:]
    if not 1 <= deadline <= 600 or os.name != "posix" or not arguments:
        print("expected a bounded POSIX process invocation", file=sys.stderr)
        return 2
    if capture_stdout and not can_observe_exit():
        print("bounded capture requires POSIX process-exit notification", file=sys.stderr)
        return 2
    return run(arguments[0], arguments[1:], deadline, capture_stdout=capture_stdout)


if __name__ == "__main__":
    sys.exit(main())

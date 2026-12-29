"""Run one legal generated schedule in a fresh process-backed SQLite receiver."""

import argparse
import json
import sys
import tempfile
from pathlib import Path
from typing import cast

from replay_conformance import execute
from replay_records import Schedule


def main() -> int:
    """Read a bounded schedule from the Rust campaign and return observations."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("variant", choices=("bound", "unbound"))
    args = parser.parse_args()
    raw = sys.stdin.buffer.read(256 * 1024 + 1)
    if len(raw) > 256 * 1024:
        raise ValueError("Campaign schedule exceeds the byte limit")
    schedule = cast("Schedule", json.loads(raw))
    if len(schedule["steps"]) > 16:
        raise ValueError("Campaign schedule exceeds the step limit")
    try:
        with tempfile.TemporaryDirectory() as directory:
            result = execute(
                Path(directory) / "receiver.db", args.variant, schedule, probe_end=False
            )
    except TimeoutError:
        print("Replay Identity receiver did not complete a process barrier", file=sys.stderr)
        return 3
    print(json.dumps(result))
    return 0


if __name__ == "__main__":
    sys.exit(main())

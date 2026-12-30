"""Generate identical, answer-free Retry Backlog exercises for docs and the browser."""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def write_workers(source: Path) -> None:
    # Only the regression model should predict the results. Keep all queries.
    retry = (ROOT / "examples/retry-backlog/retry_backlog.model").read_bytes()
    retry = re.sub(
        rb"(?m)^(  (?:check|find) .+?) expect (?:holds|violation|found)(?=\r?$)",
        rb"\1",
        retry,
    )
    update = b"completed := completed or head(queue) == Fresh"
    if retry.count(update) != 1:
        raise ValueError("Retry Backlog needs one completion update for the exercise")
    (source / "worker-a.model").write_bytes(b"// Worker A\n" + retry)
    changed = retry.replace(update, b"completed := completed")
    (source / "worker-b.model").write_bytes(b"// Worker B\n" + changed)


if __name__ == "__main__":
    write_workers(Path(sys.argv[1]))

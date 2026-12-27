"""Reject an otherwise valid trace from a different policy and malformed TLC evidence."""

import argparse
import hashlib
import json
import tempfile
from collections.abc import Callable
from pathlib import Path

from compare import native_witness
from oracle import tlc_witness


def rejected(read: Callable[[], object], reason: str) -> None:
    try:
        read()
    except ValueError as error:
        if reason not in str(error):
            raise
    else:
        raise ValueError(f"Malformed evidence was accepted instead of reporting {reason}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    output = parser.parse_args().output
    source = Path(__file__).resolve().parents[1] / "write_skew.model"
    source_sha256 = hashlib.sha256(source.read_bytes()).hexdigest()
    wrong_policy = output / "traces" / "Snapshot-HasCommit.trace.json"
    # Both policies admit this exact path; its selection still matters.
    rejected(
        lambda: native_witness(wrong_policy, ("ReadValidated", "HasCommit"), source_sha256),
        "selection identity",
    )

    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "tampered-tlc.json"
        original = (output / "Snapshot-Invariant.json").read_text()
        result = json.loads(original)
        state = result["counterexample"]["action"][0][0][1]
        state["online"]["Ben"] = 1
        path.write_text(json.dumps(result))
        rejected(lambda: tlc_witness(path), "Non-Boolean value")

        result = json.loads(original)
        state = result["counterexample"]["state"][0][1]
        state["online"]["Guest"] = True
        path.write_text(json.dumps(result))
        rejected(lambda: tlc_witness(path), "worker keys")
    print("Write-skew oracle rejected a swapped policy witness and malformed TLC states")


if __name__ == "__main__":
    main()

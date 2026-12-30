"""Capture a split SQLite delivery at the caller's command boundary."""

import argparse
import json
import signal
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import closing
from pathlib import Path
from typing import Literal, get_args

import receiver
from plan import SAFE_SCOPE
from recording_exports import inbox
from recording_exports.contract import (
    Capture,
    Json,
    action,
    atom_binding,
    command,
    digest,
    encode,
    literal,
    load,
    mapping,
    require,
)
from run import Worker
from split_run import observed_storage, park_after_effect, persist_marker

Case = Literal["complete", "missing-marker", "interrupted"]
REVISION = "durable-inbox-sqlite-operation/1"
SOURCE = Path(__file__).resolve().parents[1] / "durable_inbox.model"


def operation_mapping(internal_steps: int) -> Json:
    return {
        "schema": "model-workbench/operation-mapping/v1",
        "observations": mapping(
            REVISION,
            ["phase", "inbox", "applications"],
            [
                command(
                    "submit", ["request"], action("submit", literal("checkpoint"), request=True)
                ),
                command("deliver", ["request"], action("apply", literal("ack"), request=True)),
            ],
        ),
        "operations": [
            {
                "command": "deliver",
                "internal": [
                    {
                        "action": "recordMarker",
                        "arguments": [{"parameter": "r", "input": "request"}],
                    }
                ],
                "internal_steps": internal_steps,
                "complete_when": [atom_binding("pending", "Write", "Idle")],
            }
        ],
    }


def capture(case: Case, source: bytes, mapping_bytes: bytes) -> tuple[Json, Json]:
    request = "First"
    arguments = [atom_binding("request", "Request", request)]
    with tempfile.TemporaryDirectory(prefix="inbox-application-command-") as directory:
        path = Path(directory) / "inbox.sqlite"
        worker = Worker(path, "split")
        try:
            initial = observed_storage(path)
            # Submit is a sender-side checkpoint. The receiver first sees deliver.
            steps = [
                {
                    "command": "submit",
                    "arguments": arguments,
                    "reply": "checkpoint",
                    "destination": inbox.observed({"phase": "Running", **initial}),
                }
            ]
            if case == "missing-marker":
                # Test fault: make SQLite silently omit the marker insert.
                with closing(sqlite3.connect(path, isolation_level=None, timeout=2)) as db:
                    db.execute(
                        "CREATE TRIGGER omit_marker BEFORE INSERT ON inbox "
                        "BEGIN SELECT RAISE(IGNORE); END"
                    )
            after_effect = park_after_effect(worker, path, request, 1)
            if case == "interrupted":
                worker.crash()
                boundary = observed_storage(path)
                reply = None
                exit_code = worker.process.exitcode
            else:
                # The recorder never emits these test barriers as caller commands.
                persist_marker(worker, request)
                worker.pipe.send(("release",))
                require(worker.message() == ("ack", request), "missing caller acknowledgement")
                reply = "ack"
                exit_code = None
                boundary = observed_storage(path)
                steps.append(
                    {
                        "command": "deliver",
                        "arguments": arguments,
                        "reply": reply,
                        "destination": inbox.observed({"phase": "Running", **boundary}),
                    }
                )
            worker.close()
        except BaseException:
            # close() already handles cleanup when it terminates abnormally.
            if not worker.pipe.closed:
                worker.abort()
            raise
    metadata = {
        "initial": initial,
        "after_effect": after_effect,
        "boundary": boundary,
        "reply": reply,
        "receiver_exit": exit_code,
    }
    recording = Capture(
        digest(source),
        digest(
            encode(
                [
                    digest(Path(receiver.__file__).read_bytes()),
                    digest(Path(__file__).read_bytes()),
                    case,
                ]
            )
        ),
        SAFE_SCOPE,
        "AtMostOnce",
    ).recording(
        "Split",
        "EffectFirst",
        REVISION,
        inbox.observed({"phase": "Running", **initial}),
        steps,
        complete=reply is not None,
    )
    recording["mapping_sha256"] = digest(mapping_bytes)
    return recording, metadata


def verify(output: Path, workbench: Path, case: Case, internal_steps: int, evidence: Json) -> None:
    # Derive the expected report from physical observations and the one-step
    # operation contract. Keep the SQLite checks independent of model values.
    effect = {"application_rows": {"First": 1}, "markers": []}
    require(
        evidence["initial"] == {"application_rows": {}, "markers": []}, "nonempty initial database"
    )
    require(evidence["after_effect"] == effect, "split write did not reach the effect barrier")
    require(
        evidence["boundary"] == {**effect, "markers": ["First"] if case == "complete" else []},
        "control did not produce the intended durable writes",
    )
    if case == "interrupted":
        require(
            evidence["reply"] is None and evidence["receiver_exit"] == -signal.SIGKILL,
            "interrupted control must end before any reply",
        )
        expected = (3, "unresolved", 2, "interrupted")
    else:
        require(
            evidence["reply"] == "ack" and evidence["receiver_exit"] is None,
            "missing successful reply",
        )
        if internal_steps == 0:
            expected = (3, "unresolved", 2, "budget")
        elif evidence["boundary"]["markers"]:
            expected = (0, "matched", None, None)
        else:
            expected = (1, "mismatch", 2, None)

    process = subprocess.run(
        [
            str(workbench.resolve()),
            "check-recording",
            "inbox.model",
            "--scenario",
            "Split",
            "--operation-mapping",
            "mapping.json",
            "--recording",
            "recording.json",
            "--json",
        ],
        cwd=output,
        capture_output=True,
        check=False,
        timeout=30,
    )
    with (output / "check.json").open("xb") as stream:
        stream.write(process.stdout)
    require(
        bool(process.stdout),
        f"Workbench produced no report: {process.stderr.decode(errors='replace')}",
    )
    report = json.loads(process.stdout)
    recording, recording_digest = load(output / "recording.json")
    require(
        report["schema"] == "model-workbench/operation-recording-check/v1"
        and report["source_sha256"] == digest((output / "inbox.model").read_bytes())
        and report["mapping_sha256"] == digest((output / "mapping.json").read_bytes())
        and report["recording_sha256"] == recording_digest
        and report["scenario"] == "Split"
        and all(
            report.get(field) == recording[field]
            for field in ("property", "instance", "implementation_revision", "mapping_revision")
        )
        and report["completion"] == ("interrupted" if case == "interrupted" else "complete"),
        "report does not identify this captured operation",
    )
    result = report["result"]
    actual = (process.returncode, result["status"], result.get("step"), result.get("reason"))
    require(actual == expected, f"expected {expected}, received {actual}")
    if result["status"] == "matched":
        require(result["command_ends"] == [1, 3], "expected two external commands")
        require(
            [step["action"] for step in result["path"]["steps"]]
            == ["submit", "apply", "recordMarker"],
            "missing original-model action evidence",
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=get_args(Case), required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--internal-steps", type=int, choices=(0, 1), default=1)
    parser.add_argument(
        "--workbench", type=Path, help="check the recording against the SQLite oracle"
    )
    args = parser.parse_args()
    source = SOURCE.read_bytes()
    mapping_bytes = encode(operation_mapping(args.internal_steps))
    recording, evidence = capture(args.case, source, mapping_bytes)
    args.output.mkdir()
    for name, payload in (
        ("inbox.model", source),
        ("mapping.json", mapping_bytes),
        ("recording.json", encode(recording)),
        ("sqlite-observations.json", encode(evidence)),
    ):
        with (args.output / name).open("xb") as stream:
            stream.write(payload)
    if args.workbench is not None:
        verify(args.output, args.workbench, args.case, args.internal_steps, evidence)
    return 0


if __name__ == "__main__":
    sys.exit(main())

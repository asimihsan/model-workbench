"""Qualify the crash, stale acknowledgment, and delivery schedules with native replay."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from replay_records import (
        JsonObject,
        ModelReceipt,
        Oracle,
        RawBindings,
        Schedule,
        ScheduleReceipt,
        ScheduleStep,
        StateValue,
    )

MODEL = Path(__file__).resolve().parent.parent / "replay_identity.model"
WORK_LIMIT = "200000"
STATE_SORTS = {
    "generation": "Generation",
    "cursor": "Position",
    "reset": "Reset",
    "process": "Process",
    "oldAckPending": "bool",
    "sent": "Position",
    "recovered": "bool",
    "earlyStale": "bool",
    "lastAck": "Ack",
}
INITIAL: dict[str, StateValue] = {
    "generation": "Original",
    "cursor": "First",
    "reset": "Unrequested",
    "process": "Connected",
    "oldAckPending": False,
    "sent": "First",
    "recovered": False,
    "earlyStale": False,
    "lastAck": "None",
}
PREFIX: Oracle = (
    ("sendOriginalSecond", {"sent": "Second", "oldAckPending": True}),
    ("requestReset", {"reset": "Requested"}),
    (
        "acceptReset",
        {"reset": "Accepted", "cursor": "Empty", "generation": "Renewed", "sent": "Empty"},
    ),
    ("crash", {"process": "Down"}),
    ("restart", {"process": "Disconnected", "recovered": True}),
    ("reconnect", {"process": "Connected"}),
    ("replayFirst", {"sent": "First"}),
)
STALE: dict[str, StateValue] = {"earlyStale": True, "oldAckPending": False}
BOUND: Oracle = (
    *PREFIX,
    ("receiveOriginalAck", {**STALE, "lastAck": "Rejected"}),
    ("confirmFirst", {"cursor": "First", "lastAck": "AcceptedFresh"}),
    ("replaySecond", {"sent": "Second"}),
    ("confirmSecond", {"cursor": "Second"}),
)
UNBOUND: Oracle = (
    *PREFIX,
    ("receiveOriginalAck", {**STALE, "lastAck": "AcceptedStale", "cursor": "Second"}),
)


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def native(cli: Path, *arguments: str | Path) -> bytes:
    result = subprocess.run([cli, *arguments], capture_output=True, check=False, timeout=60)
    if result.returncode:
        raise ValueError(f"Native {arguments[0]} failed ({result.returncode}): {result.stderr!r}")
    return result.stdout


def typed(name: str, sort: str, value: StateValue) -> JsonObject:
    if sort == "bool":
        return {"name": name, "value": {"kind": "bool", "value": value}}
    return {"name": name, "value": {"kind": "atom", "value": {"sort": sort, "name": value}}}


def verify_state(bindings: RawBindings, expected: dict[str, StateValue], position: int) -> None:
    fields = {binding["name"]: binding for binding in bindings}
    if len(bindings) != len(fields) or fields != {
        name: typed(name, sort, expected[name]) for name, sort in STATE_SORTS.items()
    }:
        raise ValueError(f"Unexpected typed checkpoint at state {position}")
    if any(
        type(fields[name]["value"]["value"]) is not bool
        for name, sort in STATE_SORTS.items()
        if sort == "bool"
    ):
        raise ValueError(f"Unexpected Boolean value at state {position}")


def project(witness: JsonObject, oracle: Oracle) -> Schedule:
    expected = INITIAL.copy()
    verify_state(witness["initial"], expected, 0)
    steps = witness["steps"]
    if len(steps) != len(oracle):
        raise ValueError("Unexpected schedule length")
    checkpoints: list[ScheduleStep] = []
    for position, (step, (action, changed)) in enumerate(zip(steps, oracle, strict=True), 1):
        if step["action"] != action or step["arguments"] != []:
            raise ValueError(f"Unexpected call at step {position}")
        expected.update(changed)
        verify_state(step["destination"], expected, position)
        checkpoints.append({"action": action, "state": step["destination"]})
    return {"initial": witness["initial"], "steps": checkpoints}


def check(
    cli: Path,
    source: Path,
    revision: str,
    scenario: str,
    prop: str,
    verdict: str,
    policy: str,
    trace: Path | None = None,
) -> JsonObject:
    arguments = [
        "check",
        source,
        "--scenario",
        scenario,
        "--property",
        prop,
        "--work-limit",
        WORK_LIMIT,
        "--json-v1",
    ]
    if trace is not None:
        arguments.extend(["--trace", trace])
    report = json.loads(native(cli, *arguments))
    result = report["result"]
    request = report["request"]
    selection = result["selection"]
    if (
        report["schema"] != "model-workbench/check/v1"
        or report["engine"]["revision"] != revision
        or report["source_sha256"] != digest(source.read_bytes())
        or report["diagnostic"] is not None
        or (request["scenario"], request["property"]) != (scenario, prop)
        or request["options"]["work_limit"] != WORK_LIMIT
        or (selection["model"], selection["scenario"], selection["property"])
        != ("ReplayIdentity", scenario, prop)
        or selection["bindings"] != [typed("policy", "Policy", policy)]
        or (result["verdict"], result["expectation"], result["judgement"])
        != (verdict, verdict, "met")
    ):
        raise ValueError(f"Unexpected native check receipt for {scenario}/{prop}")
    return report


def replay_schedule(
    cli: Path,
    source: Path,
    revision: str,
    scenario: str,
    prop: str,
    verdict: str,
    policy: str,
    oracle: Oracle,
    trace: Path,
) -> ScheduleReceipt:
    report = check(cli, source, revision, scenario, prop, verdict, policy, trace)
    raw = trace.read_bytes()
    trace_record = report["evidence"]["trace"]
    if trace_record["status"] != "saved" or trace_record["sha256"] != digest(raw):
        raise ValueError(f"Unexpected native trace receipt for {scenario}/{prop}")
    envelope = json.loads(raw)
    payload = envelope["payload"]
    if (
        envelope["version"] != 1
        or payload["model"] != "ReplayIdentity"
        or payload["source_sha256"] != report["source_sha256"]
        or (payload["scenario"], payload["property"]) != (scenario, prop)
        or payload["bindings"] != [typed("policy", "Policy", policy)]
    ):
        raise ValueError(
            f"Trace does not match the selected model, policy, and property: {trace.name}"
        )
    replay = native(cli, "replay", source, trace, "--work-limit", WORK_LIMIT).decode()
    replay_prefix = "verdict=valid-replay work="
    work = [
        line.removeprefix(replay_prefix)
        for line in replay.splitlines()
        if line.startswith(replay_prefix)
    ]
    if len(work) != 1 or not work[0].isdigit():
        raise ValueError(f"Strict replay did not confirm {trace.name}")
    return {
        "scenario": scenario,
        "property": prop,
        "verdict": verdict,
        "trace": trace_record,
        "trace_file": trace.name,
        "replay_work": work[0],
        "schedule": project(payload["witness"], oracle),
    }


def qualify(cli: Path, revision: str, output: Path) -> ModelReceipt:
    output.mkdir()
    source = output / MODEL.name
    source.write_bytes(MODEL.read_bytes())
    safety = check(cli, source, revision, "Bound", "CursorWithinReplay", "holds", "MatchGeneration")
    stats = safety["result"]["stats"]
    # Full graph counts from independent enumeration, covering only the holding check.
    if (stats["states"], stats["named_edges"]) != ("26", "26"):
        raise ValueError("Unexpected graph for the completed Bound check")
    cases = [
        replay_schedule(
            cli,
            source,
            revision,
            "Bound",
            "DeliveredAfterStale",
            "found",
            "MatchGeneration",
            BOUND,
            output / "bound.trace.json",
        ),
        replay_schedule(
            cli,
            source,
            revision,
            "Unbound",
            "CursorWithinReplay",
            "violation",
            "IgnoreGeneration",
            UNBOUND,
            output / "unbound.trace.json",
        ),
    ]
    report: ModelReceipt = {
        "schema": "model-workbench/replay-identity-case/v1",
        "engine": safety["engine"],
        "source_sha256": safety["source_sha256"],
        "bound_safety": safety["result"],
        "cases": cases,
    }
    (output / "case.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return report


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workbench", required=True, type=Path)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    report = qualify(args.workbench.resolve(strict=True), args.revision, args.output)
    print(
        json.dumps(
            {
                "source_sha256": report["source_sha256"],
                "engine": report["engine"],
                "bound_safety": report["bound_safety"]["verdict"],
                "strict_replays": len(report["cases"]),
                "steps": [len(case["schedule"]["steps"]) for case in report["cases"]],
            }
        )
    )


if __name__ == "__main__":
    main()

"""Replay generated and reduced Durable Inbox schedules against SQLite."""

import argparse
import hashlib
import json
import sys
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import cast

from plan import IDS, SAFE_SCOPE, require
from record_inbox import Command, Observation, Recording, Variant, record

MAX_BYTES = 256 * 1024
MAX_STEPS = 16
SOURCE = Path(__file__).resolve().parents[1] / "durable_inbox.model"


@dataclass(frozen=True)
class Schedule:
    commands: tuple[Command, ...]
    receiver: Variant
    initial: dict[str, object]
    checkpoints: tuple[dict[str, object], ...]


def object_fields(value: object) -> dict[str, object]:
    if not isinstance(value, dict) or not all(isinstance(key, str) for key in value):
        raise ValueError("expected a JSON object")
    return cast("dict[str, object]", value)


def unique_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    fields = dict(pairs)
    require(len(fields) == len(pairs), "duplicate field in the minimization report")
    return fields


def observed_fields(value: object) -> dict[str, object]:
    fields = object_fields(value)
    counts = fields.get("applications")
    markers = fields.get("markers")
    require(
        isinstance(counts, list)
        and len(counts) == len(IDS)
        and all(type(count) is int and count >= 0 for count in counts),
        "expected nonnegative integer application counts",
    )
    require(
        isinstance(markers, list)
        and len(markers) == len(IDS)
        and all(type(marker) is bool for marker in markers),
        "expected Boolean durable markers",
    )
    return fields


def storage_fields(observation: Observation) -> dict[str, object]:
    require(set(observation.application_rows) <= set(IDS), "unknown persisted request")
    require(set(observation.markers) <= set(IDS), "unknown durable marker")
    return {
        "phase": observation.phase.lower(),
        "applications": [observation.application_rows.get(request, 0) for request in IDS],
        "markers": [request in observation.markers for request in IDS],
    }


def parse_command(value: object) -> Command:
    item = object_fields(value)
    label = item.get("request")
    request = {"first": "First", "second": "Second"}.get(label) if isinstance(label, str) else None
    match item.get("action"):
        case "submit" if isinstance(request, str) and request in IDS:
            return Command("submit", request)
        case "deliver" if isinstance(request, str) and request in IDS:
            return Command("deliver", request)
        case "crash" if label is None:
            return Command("crash")
        case "recover" if label is None:
            return Command("recover")
        case _:
            raise ValueError("unsupported command in the minimization recording")


def schedule(value: object, source_digest: str, receiver: Variant) -> Schedule:
    report = object_fields(value)
    commands = report.get("commands")
    if not isinstance(commands, list) or not 1 <= len(commands) <= MAX_STEPS:
        raise ValueError("expected a bounded command sequence")
    recording = object_fields(report.get("recording"))
    identity = object_fields(recording.get("identity"))
    require(
        identity.get("policy") == "safe"
        and identity.get("property") == "AtMostOnce"
        and identity.get("source_sha256") == source_digest
        and identity.get("projection") == "effects_and_replies",
        "recording has the wrong model or observation mapping",
    )
    expected_instance = {
        "scope": SAFE_SCOPE,
        "bindings": [
            {
                "name": "policy",
                "value": {"kind": "atom", "value": {"sort": "Policy", "name": "Atomic"}},
            }
        ],
    }
    require(identity.get("instance") == expected_instance, "recording has the wrong Safe instance")
    expected_receiver = "atomic" if receiver == "durable" else receiver
    require(
        recording.get("receiver") == expected_receiver
        and type(recording.get("version")) is int
        and recording.get("version") == 1,
        "recording has the wrong receiver or version",
    )
    steps = recording.get("steps")
    if not isinstance(steps, list) or len(commands) != len(steps):
        raise ValueError("recording has the wrong number of checkpoints")
    parsed = tuple(parse_command(command) for command in commands)
    checkpoints = tuple(object_fields(step) for step in steps)
    for command, checkpoint in zip(parsed, checkpoints, strict=True):
        require(
            parse_command(checkpoint.get("command")) == command,
            "checkpoint differs from the requested command",
        )
        observed_fields(checkpoint.get("observed"))
    return Schedule(parsed, receiver, observed_fields(recording.get("initial")), checkpoints)


def compare(plan: Schedule) -> Recording:
    capture = record(plan.commands, plan.receiver)
    if capture.interruption is not None:
        raise TimeoutError(capture.interruption)
    if capture.initial is None:
        raise ValueError("SQLite capture has no initial observation")
    require(storage_fields(capture.initial) == plan.initial, "initial storage differs")
    for index, (actual, checkpoint) in enumerate(
        zip(capture.checkpoints, plan.checkpoints, strict=True), start=1
    ):
        require(
            storage_fields(actual.observed) == checkpoint.get("observed"),
            f"SQLite storage differs at step {index}",
        )
        if actual.command.name == "deliver":
            reply = object_fields(checkpoint.get("reply"))
            expected_reply = {"applied": "applied", "duplicate": "deduplicated"}
            outcome = reply.get("outcome")
            require(
                isinstance(outcome, str)
                and outcome in expected_reply
                and actual.observed.reply == expected_reply[outcome]
                and reply.get("request") == str(actual.command.request).lower(),
                f"SQLite delivery reply differs at step {index}",
            )
    return capture


def verify(raw: bytes, revision: str) -> dict[str, object]:
    if len(raw) > MAX_BYTES:
        raise ValueError("minimization report exceeds its byte limit")
    source_digest = hashlib.sha256(SOURCE.read_bytes()).hexdigest()
    report = object_fields(json.loads(raw, object_pairs_hook=unique_object))
    request = report.get("target")
    if request not in ("first", "second") or report.get("stop") != "no_further_deletion":
        raise ValueError("expected a fully reduced request effect failure")
    target = IDS[0] if request == "first" else IDS[1]
    original = schedule(report.get("original"), source_digest, "volatile")
    reduced = schedule(report.get("reduced"), source_digest, "volatile")
    retained = iter(original.commands)
    require(
        len(reduced.commands) < len(original.commands)
        and all(command in retained for command in reduced.commands),
        "reduction did not delete commands from the original",
    )
    repaired_original = schedule(report.get("repaired_original"), source_digest, "durable")
    repaired_reduced = schedule(report.get("repaired_reduced"), source_digest, "durable")
    require(
        repaired_original.commands == original.commands
        and repaired_reduced.commands == reduced.commands,
        "repaired captures use different commands",
    )
    results: dict[str, object] = {}
    for name, plan, effects in (
        ("original", original, 2),
        ("reduced", reduced, 2),
        ("repaired_original", repaired_original, 1),
        ("repaired_reduced", repaired_reduced, 1),
    ):
        capture = compare(plan)
        last = capture.checkpoints[-1]
        require(
            last.command == Command("deliver", target)
            and last.observed.phase == "Restarted"
            and last.observed.application_rows.get(target) == effects
            and all(
                item.observed.application_rows.get(target, 0) <= 1
                for item in capture.checkpoints[:-1]
            ),
            f"{name} did not reproduce the expected effect count at the retry",
        )
        results[name] = asdict(capture)
    return {
        "schema": "model-workbench/inbox-sqlite-minimization/v1",
        "revision": revision,
        "source_sha256": source_digest,
        "minimization_sha256": hashlib.sha256(raw).hexdigest(),
        "captures": results,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recording", type=Path)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    try:
        with args.recording.open("rb") as file:
            evidence = verify(file.read(MAX_BYTES + 1), args.revision)
    except TimeoutError as error:
        print(str(error), file=sys.stderr)
        return 3
    print(json.dumps(evidence, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())

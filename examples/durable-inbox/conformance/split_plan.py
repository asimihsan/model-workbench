"""Preflight the replayed effect-before-marker schedule before starting SQLite."""

import hashlib
import json
import re
from collections.abc import Sequence
from pathlib import Path

from inbox_records import JsonObject
from plan import IDS, SAFE_SCOPE, SOURCE, Row, atom, fields, native_payload, project, require

ACTIONS = ("initial", "submit", "apply", "crash", "recover", "apply")
PHASES = ("Running", "Running", "Running", "Down", "Restarted", "Restarted")
COUNTS = (0, 0, 1, 1, 1, 2)


def validate(rows: Sequence[Row]) -> tuple[Row, ...]:
    require(tuple(row.action for row in rows) == ACTIONS, "wrong split action schedule")
    request = rows[1].identity
    require(request in IDS, "wrong split request identity")
    require(
        tuple(row.identity for row in rows) == (None, request, request, None, None, request),
        "split delivery changed request",
    )
    require(tuple(row.phase for row in rows) == PHASES, "wrong split crash boundary")
    require(not any(row.acknowledged for row in rows), "split trace acknowledges before the crash")
    expected = [tuple(count if name == request else 0 for name in IDS) for count in COUNTS]
    require([row.counts for row in rows] == expected, "wrong split applications")
    return tuple(rows)


def decode(data: JsonObject) -> tuple[Row, ...]:
    require(
        (data["source_sha256"], data["scenario"], data["property"])
        == (SOURCE, "Split", "AtMostOnce"),
        "split source or query differs",
    )
    instance = data["instance"]
    const = fields(instance["bindings"])
    require(
        instance["scope"] == SAFE_SCOPE
        and set(const) == {"policy"}
        and atom(const["policy"], "Policy") == "EffectFirst",
        "wrong split instance",
    )
    work = data["work"]
    require(
        set(work) == {"atomic_check", "search", "replay"}
        and all(
            isinstance(value, str) and re.fullmatch(r"[1-9][0-9]*", value)
            for value in work.values()
        ),
        "invalid split producer work",
    )
    trace = json.loads(data["trace_json"])
    require(trace["version"] == 1, "expected a finite split trace")
    payload = trace["payload"]
    require(
        (payload["source_sha256"], payload["model"], payload["scenario"], payload["property"])
        == (SOURCE, "DurableInbox", "Split", "AtMostOnce")
        and payload["bindings"] == instance["bindings"],
        "split trace does not match the handoff",
    )
    witness = payload["witness"]
    states = [witness["initial"]]
    rows = [project("initial", None, states[0])]
    for step in witness["steps"]:
        args = fields(step["arguments"])
        require(set(args) in (set(), {"r"}), "bad split parameter names")
        request = atom(args["r"], "Request") if args else None
        states.append(step["destination"])
        rows.append(project(step["action"], request, states[-1]))
    validated = validate(rows)
    request = validated[1].identity
    require(request == data["request"], "split request differs from the witness")
    for i, state in enumerate(states):
        fields_at_step = fields(state)
        require(fields_at_step["inbox"] == {"kind": "set", "value": []}, "unexpected split marker")
        expected_pending = f"AwaitingMarker({request})" if i in (2, 5) else "Idle"
        require(
            atom(fields_at_step["pending"], "Write") == expected_pending, "wrong marker boundary"
        )
    return validated


def load_plan(program: Path, revision: str) -> tuple[tuple[Row, ...], dict[str, object]]:
    data, provenance = native_payload(program, revision, "--split")
    rows = decode(data)
    return rows, {
        **provenance,
        "origin": "workbench-split-invariant",
        "native_replay": True,
        "scenario": data["scenario"],
        "property": data["property"],
        "instance": data["instance"],
        "source_sha256": data["source_sha256"],
        "trace_sha256": hashlib.sha256(data["trace_json"].encode()).hexdigest(),
        "work": data["work"],
        "schedule": [(row.action, row.identity) for row in rows],
    }

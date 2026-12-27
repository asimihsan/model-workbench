"""Preflight the internal handoff from the native Durable Inbox case producer."""

import hashlib
import json
import re
import subprocess
import tempfile
from collections.abc import Sequence
from pathlib import Path
from typing import NamedTuple

from inbox_records import JsonObject, Provenance

SOURCE = "322435f3139a7cce92df50af0a51e64f053eff2b1575e287827f0f0550783349"
IDS = ("First", "Second")
SAFE_SCOPE = {
    "Request": list(IDS),
    "Count": ["Never", "Once", "Repeated"],
    "Policy": ["Atomic", "EffectFirst", "VolatileDedup", "VolatileEffect"],
    "Phase": ["Running", "Down", "Restarted"],
    "Write": ["Idle", "AwaitingMarker(First)", "AwaitingMarker(Second)"],
}
SHAPE = (
    ("initial", None),
    ("submit", "First"),
    ("commit", "First"),
    ("crash", None),
    ("recover", None),
    ("duplicate", "First"),
)
HANDOFF_LIMIT = 64 * 1024


class Row(NamedTuple):
    action: str
    identity: str | None
    phase: str
    counts: tuple[int, int]
    acknowledged: tuple[str, ...]


def require(ok: object, reason: str) -> None:
    if not ok:
        raise ValueError(reason)


def validate(rows: Sequence[Row]) -> tuple[Row, ...]:
    require(tuple(r[:2] for r in rows) == SHAPE, "unsupported or incomplete schedule")
    require(
        tuple(r.phase for r in rows)
        == ("Running", "Running", "Running", "Down", "Restarted", "Restarted"),
        "wrong crash boundary",
    )
    require(not any(r.acknowledged for r in rows), "expected a pre-ACK case")
    require(
        [r.counts for r in rows] == [(0, 0)] * 2 + [(1, 0)] * 4, "Safe application count changed"
    )
    return tuple(rows)


def atom(value: JsonObject, sort: str) -> str:
    require(value["kind"] == "atom" and value["value"]["sort"] == sort, "wrong sort")
    name = value["value"]["name"]
    if not isinstance(name, str):
        raise TypeError("invalid atom name")
    return name


def fields(bindings: Sequence[JsonObject]) -> dict[str, JsonObject]:
    result = {item["name"]: item["value"] for item in bindings}
    require(len(result) == len(bindings), "duplicate binding")
    return result


def project(action: str, identity: str | None, state: Sequence[JsonObject]) -> Row:
    f = fields(state)
    require(f["applications"]["kind"] == "map", "expected a map")
    pairs = f["applications"]["value"]
    by_id = {atom(k, "Request"): atom(v, "Count") for k, v in pairs}
    require(len(pairs) == 2 and set(by_id) == set(IDS), "incomplete application map")
    counts = {"Never": 0, "Once": 1, "Repeated": 2}
    require(f["acknowledged"]["kind"] == "set", "bad ACK set")
    ack = tuple(atom(v, "Request") for v in f["acknowledged"]["value"])
    return Row(
        action,
        identity,
        atom(f["phase"], "Phase"),
        (counts[by_id["First"]], counts[by_id["Second"]]),
        ack,
    )


def grounded_call(name: str, for_request: bool = False) -> JsonObject:
    arguments = []
    if for_request:
        arguments.append(
            {
                "name": "r",
                "value": {"kind": "atom", "value": {"sort": "Request", "name": "First"}},
            }
        )
    return {"name": name, "arguments": arguments}


def decode(data: JsonObject) -> tuple[Row, ...]:
    # The producer has already replayed the artifact. Validate that its
    # schedule exercises this test before starting a receiver.
    require(data["source_sha256"] == SOURCE and data["scenario"] == "Safe", "model drift")
    const = fields(data["instance"]["bindings"])
    require(
        set(const) == {"policy"} and atom(const["policy"], "Policy") == "Atomic", "wrong instance"
    )
    require(data["instance"]["scope"] == SAFE_SCOPE, "wrong Safe scope")
    require(data["indices"] == {"signal": 3, "terminal": 4}, "wrong monitor indices")
    require(
        data["monitor"]
        == {
            "trigger": "CrashBeforeAck",
            "signal": grounded_call("recover"),
            "clearing_call": grounded_call("ack", for_request=True),
            "terminal_call": grounded_call("duplicate", for_request=True),
        },
        "wrong monitor",
    )
    work = data["work"]
    require(
        set(work) == {"pin", "search", "replay"}
        and all(
            isinstance(value, str) and re.fullmatch(r"[1-9][0-9]*", value)
            for value in work.values()
        ),
        "invalid producer work",
    )
    w = data["witness"]
    rows = [project("initial", None, w["initial"])]
    for step in w["steps"]:
        args = fields(step["arguments"])
        require(set(args) in (set(), {"r"}), "bad parameter names")
        rid = atom(args["r"], "Request") if args else None
        rows.append(project(step["action"], rid, step["destination"]))
    return validate(rows)


def native_payload(program: Path, revision: str, *args: str) -> tuple[JsonObject, Provenance]:
    require(re.fullmatch(r"[0-9a-f]{40}", revision), "a full producer revision is required")
    path = program.resolve(strict=True)
    digest_before = sha256(path)
    with tempfile.TemporaryFile() as output:
        result = subprocess.run([path, *args], check=False, stdout=output, timeout=30)
        if result.returncode == 3:
            raise TimeoutError("model work cutoff")
        require(result.returncode == 0, f"native producer exit {result.returncode}")
        output.seek(0)
        payload = output.read(HANDOFF_LIMIT + 1)
        require(len(payload) <= HANDOFF_LIMIT, "native handoff exceeds limit")
    require(sha256(path) == digest_before, "producer binary changed during preflight")
    return json.loads(payload), {
        "producer_revision": revision,
        "producer_sha256": digest_before,
        "handoff_sha256": hashlib.sha256(payload).hexdigest(),
    }


def load_plan(program: Path, revision: str) -> tuple[tuple[Row, ...], dict[str, object]]:
    data, provenance = native_payload(program, revision)
    rows = decode(data)
    return rows, {
        "origin": "workbench-action-order",
        "native_replay": True,
        "source_sha256": data["source_sha256"],
        "scenario": data["scenario"],
        "instance": data["instance"],
        "monitor": data["monitor"],
        "indices": data["indices"],
        "work": data["work"],
        "schedule": [list(step) for step in SHAPE],
        **provenance,
    }


def sha256(path: Path) -> str:
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()

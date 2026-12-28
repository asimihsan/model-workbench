"""Shared construction of the normalized CLI observation contract."""

import hashlib
import json
import signal
from dataclasses import dataclass
from pathlib import Path
from typing import Any

Json = dict[str, Any]


@dataclass(frozen=True)
class Export:
    name: str
    recording: Json
    outcome: str
    position: int
    receiver: str
    origin_scenario: str | None = None
    origin_property: str | None = None


@dataclass(frozen=True)
class Capture:
    source_sha256: str
    revision: str
    scope: dict[str, list[str]]
    property_name: str

    def recording(
        self,
        scenario: str,
        policy: str,
        mapping_revision: str,
        initial: list[Json] | None,
        steps: list[Json],
        *,
        complete: bool,
    ) -> Json:
        return {
            "schema": "model-workbench/recording/v1",
            "source_sha256": self.source_sha256,
            "scenario": scenario,
            "property": self.property_name,
            "instance": {
                "scope": self.scope,
                "bindings": [atom_binding("policy", "Policy", policy)],
            },
            "implementation_revision": self.revision,
            "mapping_revision": mapping_revision,
            "initial": initial,
            "steps": steps,
            "completion": "complete" if complete else "interrupted",
        }


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def encode(value: object) -> bytes:
    return (json.dumps(value, indent=2) + "\n").encode()


def load(path: Path) -> tuple[Json, str]:
    limit = 1024 * 1024
    with path.open("rb") as stream:
        raw = stream.read(limit + 1)
    require(len(raw) <= limit, "capture artifact exceeds the byte limit")
    data = json.loads(raw, object_pairs_hook=unique_object)
    require(isinstance(data, dict), "expected a capture JSON object")
    return data, digest(raw)


def atom(sort: str, name: str) -> Json:
    return {"kind": "atom", "value": {"sort": sort, "name": name}}


def atom_binding(field: str, sort: str, name: str) -> Json:
    return {"name": field, "value": atom(sort, name)}


def command(name: str, parameters: list[str], *alternatives: Json) -> Json:
    return {"command": name, "parameters": parameters, "alternatives": list(alternatives)}


def literal(reply: str) -> Json:
    return {"kind": "literal", "value": reply}


def action(
    name: str,
    reply: Json,
    *,
    request: bool = False,
    selector: tuple[Json, ...] = (),
) -> Json:
    arguments = [{"parameter": "r", "input": "request"}] if request else []
    return {"action": name, "when": list(selector), "arguments": arguments, "reply": reply}


def mapping(revision: str, fields: list[str], commands: list[Json]) -> Json:
    return {
        "schema": "model-workbench/observation-mapping/v1",
        "revision": revision,
        "fields": [{"field": name, "required": True} for name in fields],
        "commands": commands,
    }


def unique_object(pairs: list[tuple[str, object]]) -> Json:
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate capture JSON field")
    return result


def process_transition(
    previous_pid: int,
    pid: object,
    exitcode: object,
    *,
    restarted: bool,
    down: bool,
) -> int:
    if type(pid) is not int or pid <= 0:
        raise ValueError("invalid observed receiver PID")
    if (pid != previous_pid) != restarted or exitcode != (-signal.SIGKILL if down else None):
        raise ValueError("receiver process evidence disagrees")
    return pid

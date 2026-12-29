"""Encode an independently validated Apalache trace for strict Workbench replay."""

import hashlib
import json
from copy import deepcopy
from dataclasses import asdict
from pathlib import Path
from typing import Any

from check_one_round import require
from check_rounds import HORIZONS, SCOPES, check_witness
from delayed_oracle import NODES, PENDING
from measure_process import run_process
from round_apalache_witness import verify_trace, votes
from round_external_graph import FIELDS as EXTERNAL_FIELDS
from round_external_graph import VOTES
from round_oracle import FIELDS, Call


def atom_value(sort: str, name: str) -> dict[str, object]:
    return {"kind": "atom", "value": {"sort": sort, "name": name}}


def binding(name: str, value: dict[str, object]) -> dict[str, object]:
    return {"name": name, "value": value}


def native_state(raw: dict[str, Any]) -> list[dict[str, object]]:
    result = []
    for original, external in zip(
        (*FIELDS, "decision"), (*EXTERNAL_FIELDS, "decision"), strict=True
    ):
        decoded = [VOTES[code] for code in votes(raw[external])]
        # F's synthetic messages are already part of the guards. Its slots
        # always stay Pending in the six-replica Workbench state.
        entries = [
            [atom_value("Replica", actor), atom_value("Vote", value or PENDING)]
            for actor, value in zip(NODES + "F", [*decoded, None], strict=True)
        ]
        result.append(binding(original, {"kind": "map", "value": entries}))
    return result


def json_bytes(value: object) -> bytes:
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def envelope(payload: dict[str, object]) -> bytes:
    return json_bytes(
        {
            "version": 1,
            "sha256": hashlib.sha256(json_bytes(payload)).hexdigest(),
            "payload": payload,
        }
    )


def arguments(call: Call) -> list[dict[str, object]]:
    _, actor, *value = call
    names = [binding("p", atom_value("Replica", actor))]
    if value:
        (vote,) = value
        names.append(binding("v", atom_value("Vote", vote)))
    return names


def encode(
    trace: dict[str, Any],
    name: str,
    bound: int,
    model: Path,
) -> tuple[dict[str, Any], list[Call]]:
    scope = SCOPES[name]
    actions = verify_trace(trace, scope, bound)
    witness = {
        "initial": native_state(trace["states"][0]),
        "steps": [
            {
                "action": call[0],
                "arguments": arguments(call),
                "destination": native_state(destination),
            }
            for call, destination in zip(actions, trace["states"][1:], strict=True)
        ],
    }
    check_witness(witness, scope, "Agreement", len(actions))
    payload = {
        "source_sha256": hashlib.sha256(model.read_bytes()).hexdigest(),
        "model": "ReplicaRounds",
        "scenario": name,
        "property": "Agreement",
        "bindings": [
            binding("horizon", atom_value("Horizon", HORIZONS[scope.rounds - 1])),
            binding(
                "independent",
                {
                    "kind": "set",
                    "value": [atom_value("Replica", actor) for actor in NODES[: scope.free]],
                },
            ),
            binding("strict", {"kind": "bool", "value": scope.threshold == 4}),
        ],
        "witness": witness,
    }

    return payload, actions


def swap_last_receiver(payload: dict[str, Any]) -> dict[str, Any]:
    """Keep the external destination but claim its other enabled recipient."""
    changed = deepcopy(payload)
    step = changed["witness"]["steps"][-1]
    receiver = step["arguments"][0]["value"]["value"]["name"]
    require(step["action"] == "finishSecond" and receiver in {"B", "C"}, "Unexpected conflict path")
    step["arguments"][0] = binding("p", atom_value("Replica", "C" if receiver == "B" else "B"))
    return changed


def replay_pair(
    cli: Path, model: Path, accepted: Path, changed: Path, name: str
) -> dict[str, object]:
    """Replay the external path and require rejection of its rehashed mutant."""
    folder = accepted.parent
    stdout = folder / "workbench-replay.stdout"
    result = run_process(
        [cli, "replay", model, accepted],
        folder,
        stdout,
        folder / "workbench-replay.stderr",
        30,
        768 * 1024,
    )
    lines = stdout.read_text(encoding="utf-8").splitlines()
    require(
        result.limit is None
        and result.exit_code == 0
        and f"model=ReplicaRounds scenario={name} property=Agreement" in lines
        and any(line.startswith("verdict=valid-replay work=") for line in lines),
        "Workbench did not strictly replay the external execution",
    )
    stderr = folder / "wrong-recipient.stderr"
    rejected = run_process(
        [cli, "replay", model, changed],
        folder,
        folder / "wrong-recipient.stdout",
        stderr,
        30,
        768 * 1024,
    )
    require(
        rejected.limit is None
        and rejected.exit_code == 2
        and stderr.read_text(encoding="utf-8").strip() == "invalid witness edge 11",
        "The altered recipient was not rejected at the differing edge",
    )
    for stem, measurement in (("workbench-replay", result), ("wrong-recipient", rejected)):
        (folder / f"{stem}.measurement.json").write_text(
            json.dumps(asdict(measurement)) + "\n", encoding="utf-8"
        )
    return {
        "workbench_replay": asdict(result),
        "wrong_recipient": asdict(rejected),
        "rejected_edge": 11,
    }

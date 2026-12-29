"""Check graph sizes, decision histories and the first incomplete Ben-Or scopes."""

import hashlib
import json
from functools import cache
from pathlib import Path
from typing import Any

from check_one_round import atom, fields, require
from delayed_oracle import NODES, PENDING
from round_oracle import (
    EMPTY,
    FIELDS,
    History,
    Scope,
    decisions,
    explore,
    observations,
    successors,
)

MODEL = Path(__file__).with_name("replica_rounds.model")
HORIZONS = ("First", "Second", "Third")
SCOPES = {
    f"{name}{mode}": Scope(rounds, free)
    for rounds, name in enumerate(("One", "Two", "Three"), 1)
    for mode, free in (("Ordered", 0), ("Free", 2), ("All", 5))
}
SCOPES.update(WeakOne=Scope(1, 0, 3), WeakTwo=Scope(2, 2, 3), WeakThree=Scope(3, 2, 3))
SCHEDULE = [(name, "Agreement") for name in SCOPES] + [
    ("WeakTwo", "KeptDecision"),
    ("ThreeOrdered", "Continued"),
    ("ThreeFree", "Ahead"),
]


@cache
def reference(scope: Scope) -> tuple[int, int, dict[str, int]]:
    return explore(scope, 70000)


def check_selection(selection: dict[str, Any], name: str, prop: str) -> None:
    scope = SCOPES[name]
    bindings = fields(selection["bindings"])
    require(
        selection["model"] == "ReplicaRounds"
        and selection["scenario"] == name
        and selection["property"] == prop
        and set(bindings) == {"strict", "horizon", "independent"}
        and bindings["strict"]["kind"] == "bool"
        and bindings["strict"]["value"] is (scope.threshold == 4)
        and atom(bindings["horizon"], "Horizon") == HORIZONS[scope.rounds - 1]
        and bindings["independent"]["kind"] == "set"
        and sorted(atom(p, "Replica") for p in bindings["independent"]["value"])
        == list(NODES[: scope.free]),
        "Wrong scenario or question",
    )


def check_state(items: list[dict[str, Any]], history: History, scope: Scope) -> None:
    data = fields(items)
    require(set(data) == {*FIELDS, "decision"}, "Unexpected state fields")
    recorded = decisions(history, scope)
    for key, value in data.items():
        require(value["kind"] == "map" and len(value["value"]) == 6, "Invalid message map")
        observed = {atom(p, "Replica"): atom(v, "Vote") for p, v in value["value"]}
        expected = dict.fromkeys(NODES + "F", PENDING)
        if key == "decision":
            expected.update({p: choice for p, (_, choice) in recorded.items()})
        else:
            step = FIELDS.index(key)
            for actor, record in zip(NODES, history, strict=True):
                if len(record) > step:
                    expected[actor] = record[step]
        require(observed == expected, f"Wrong {key} history")


def check_witness(witness: dict[str, Any], scope: Scope, prop: str, depth: int) -> None:
    history = EMPTY
    check_state(witness["initial"], history, scope)
    require(len(witness["steps"]) == depth, "Unexpected witness length")
    for index, step in enumerate(witness["steps"], 1):
        args = fields(step["arguments"])
        action = step["action"]
        call = (action, atom(args["p"], "Replica"))
        if action.startswith("finish"):
            call += (atom(args["v"], "Vote"),)
        require(len(args) == len(call) - 1, "Extra binding")
        edges = successors(history, scope)
        require(call in edges, f"Impossible action at step {index}")
        history = edges[call]
        check_state(step["destination"], history, scope)
    require(prop in observations(history, scope), "Missing claimed observation")


def verify(
    result: dict[str, Any],
    name: str,
    prop: str,
    limit: int,
    digest: str,
    *,
    retain_cutoff: bool = False,
) -> None:
    scope = SCOPES[name]
    states, edges, first = reference(scope)
    check_selection(result["selection"], name, prop)
    evidence = result["evidence"]
    stats = evidence["stats"]
    require(
        result["source_sha256"] == digest
        and result["work_limit"] == str(limit)
        and evidence["kind"] == "exhaustive"
        and evidence["coverage"] == "labeled"
        and evidence["lasso"] is None
        and int(stats["structural_work"]) + int(stats["transition_work"]) == int(stats["work"])
        and 0 < int(stats["work"]) <= limit,
        "Wrong model, budget or coverage",
    )
    expected = ("violation" if prop in first else "holds") if prop == "Agreement" else "found"
    if result["verdict"] == "cutoff":
        require(
            (
                retain_cutoff
                or (limit == 50_000_000 and name in {"ThreeOrdered", "ThreeFree", "ThreeAll"})
            )
            and stats["work"] == str(limit)
            and prop == "Agreement"
            and result["judgement"] == "unresolved"
            and evidence["witness"] is None
            and 0 < int(stats["states"]) <= states
            and 0 <= int(stats["named_edges"]) <= edges,
            "Cutoff misreported",
        )
        return
    require(result["verdict"] == expected and result["judgement"] == "met", "Unexpected conclusion")
    if expected == "holds":
        require(
            stats["states"] == str(states)
            and stats["named_edges"] == str(edges)
            and evidence["witness"] is None,
            "Wrong complete graph",
        )
    else:
        check_witness(evidence["witness"], scope, prop, first[prop])


def check_batch(raw: bytes, limit: int) -> None:
    report = json.loads(raw)
    digest = hashlib.sha256(MODEL.read_bytes()).hexdigest()
    require(
        report["schema"] == "model-workbench/check-all/v2"
        and report["source_sha256"] == digest
        and report["diagnostic"] is None,
        "Wrong batch identity",
    )
    for row, (name, prop) in zip(report["rows"], SCHEDULE, strict=True):
        require(
            row["status"] == "checked"
            and row["query"]["scenario"] == name
            and row["query"]["property"] == prop,
            "Unexpected query",
        )
        verify(row["result"], name, prop, limit, digest)

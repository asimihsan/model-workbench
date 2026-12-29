"""Validate generalized Apalache disagreements against independent receive histories."""

from typing import Any

from check_one_round import require
from delayed_oracle import NODES
from round_external_graph import FIELDS, decode_columns
from round_oracle import EMPTY, Call, History, Scope, observations, successors
from verify_apalache_trace import decode_integer

VARIABLES = {*FIELDS, "decision"}
CONSTANTS = {"Rounds", "FreeCount", "DecisionVotes"}


def votes(value: object) -> tuple[int, ...]:
    if not isinstance(value, dict) or set(value) != {"#map"}:
        raise ValueError("Expected an ITF round map")
    entries = value["#map"]
    if not isinstance(entries, list) or len(entries) != len(NODES):
        raise ValueError("Expected one entry per correct replica")
    observed = {}
    for pair in entries:
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError("Expected an ITF map entry")
        replica, vote = map(decode_integer, pair)
        require(1 <= replica <= len(NODES) and replica not in observed, "Invalid round voter")
        observed[replica] = vote
    return tuple(observed[i] for i in range(1, len(NODES) + 1))


def state(raw: dict[str, Any], index: int, scope: Scope) -> History:
    require(set(raw) == {"#meta", *CONSTANTS, *VARIABLES}, "Unexpected ITF state fields")
    require(
        raw["#meta"] == {"index": index} and type(raw["#meta"]["index"]) is int, "Wrong ITF step"
    )
    require(
        (
            decode_integer(raw["Rounds"]),
            decode_integer(raw["FreeCount"]),
            decode_integer(raw["DecisionVotes"]),
        )
        == (scope.rounds, scope.free, scope.threshold),
        "Wrong ITF round scope or threshold",
    )
    return decode_columns({name: votes(raw[name]) for name in VARIABLES}, scope)


def verify_trace(trace: dict[str, Any], scope: Scope, maximum_actions: int) -> list[Call]:
    states = trace.get("states")
    if not isinstance(states, list):
        raise TypeError("Expected an ITF state array")
    params, variables = trace.get("params"), trace.get("vars")
    require(
        isinstance(params, list)
        and all(isinstance(name, str) for name in params)
        and sorted(params) == sorted(CONSTANTS)
        and isinstance(variables, list)
        and all(isinstance(name, str) for name in variables)
        and sorted(variables) == sorted(VARIABLES)
        and 1 <= len(states) <= maximum_actions + 1,
        "Wrong generalized Apalache witness inventory",
    )
    history = state(states[0], 0, scope)
    require(history == EMPTY, "Initial round state differs")
    actions = []
    for index, raw in enumerate(states[1:], 1):
        require(
            "Agreement" not in observations(history, scope), "Trace continues beyond disagreement"
        )
        target = state(raw, index, scope)
        matches = [
            call for call, reached in successors(history, scope).items() if target == reached
        ]
        require(len(matches) == 1, f"Illegal round action at step {index}")
        actions.append(matches[0])
        history = target
    require("Agreement" in observations(history, scope), "Witness does not refute Agreement")
    return actions

# SPDX-License-Identifier: MPL-2.0
"""Independently check the shortest symbolic authorization witnesses."""

from dataclasses import dataclass, replace
from typing import Any

from check_tlc import Query, constant_bindings
from generate import Scope


@dataclass(frozen=True)
class State:
    invitations: tuple[tuple[int, int, str], ...] = ()
    grants: tuple[tuple[int, int, int], ...] = ()
    delegated: tuple[int, ...] = ()
    reviewed: tuple[int, ...] = ()


def decode_integer(encoded: object) -> int:
    if not isinstance(encoded, dict) or set(encoded) != {"#bigint"}:
        raise ValueError("Expected an Apalache integer")
    text = encoded["#bigint"]
    if not isinstance(text, str) or not text.isascii() or not text.isdecimal():
        raise ValueError("Expected a nonnegative authorization ordinal")
    value = int(text)
    if str(value) != text:
        raise ValueError("Expected a canonical authorization ordinal")
    return value


def sequence(encoded: object, *, size: int | None = None) -> list[Any]:
    if not isinstance(encoded, list) or (size is not None and len(encoded) != size):
        raise ValueError("Expected an Apalache sequence of the declared shape")
    return encoded


def decode_state(raw: dict[str, Any], scope: Scope, query: Query, index: int) -> State:
    constants = constant_bindings(scope, query)
    if raw["#meta"]["index"] != index or type(raw["#meta"]["index"]) is not int:
        raise ValueError("Unexpected Apalache trace step index")
    for name, expected in constants.items():
        value = decode_integer(raw[name]) if type(expected) is int else raw[name]
        if type(value) is not type(expected) or value != expected:
            raise ValueError("Apalache witness changed the scope or policy")
    if set(raw) != set(constants) | {"#meta", "invitations", "grants", "delegated", "reviewed"}:
        raise ValueError("Unexpected state fields in the Apalache witness")
    invitations = []
    for entry in sequence(raw["invitations"]):
        if not isinstance(entry, dict) or set(entry) != {"#tup"}:
            raise ValueError("Expected an invitation tuple in the Apalache witness")
        user, workspace, phase = sequence(entry["#tup"], size=3)
        if not isinstance(phase, str) or phase not in {
            "pending",
            "revoked",
            "member",
            "acceptedRevoked",
            "removed",
        }:
            raise ValueError("Unknown invitation lifecycle phase")
        invitations.append((decode_integer(user), decode_integer(workspace), phase))
    grants = tuple(
        (decode_integer(user), decode_integer(channel), decode_integer(role))
        for user, channel, role in (sequence(entry, size=3) for entry in sequence(raw["grants"]))
    )
    return State(
        tuple(invitations),
        grants,
        tuple(map(decode_integer, sequence(raw["delegated"]))),
        tuple(map(decode_integer, sequence(raw["reviewed"]))),
    )


def verify_witness(trace: dict[str, Any], scope: Scope, query: Query) -> tuple[str, ...]:
    expected_depth = {
        Query("CrossWorkspace", "AccessIsLocal"): 3,
        Query("JointPromotion", "NoUnexpectedAdmin", 5): 5,
    }.get(query)
    states = sequence(trace["states"])
    if (
        expected_depth is None
        or sorted(sequence(trace["vars"])) != ["delegated", "grants", "invitations", "reviewed"]
        or len(states) != expected_depth + 1
    ):
        raise ValueError("Expected a shortest authorization witness of the selected kind")
    graph = [decode_state(raw, scope, query, i) for i, raw in enumerate(states)]
    (ticket,) = graph[1].invitations
    (grant,) = graph[-1].grants
    guest, workspace, _ = ticket
    user, channel, role = grant
    if not (
        user == guest
        and 0 < guest < scope.users
        and 0 <= workspace < scope.workspaces
        and 0 <= channel < scope.channels
        and 0 <= role < scope.roles
    ):
        raise ValueError("The invitation and grant do not belong to the same valid guest")
    issued = State(invitations=((user, workspace, "pending"),))
    accepted = State(invitations=((user, workspace, "member"),))
    if graph[:3] != [State(), issued, accepted]:
        raise ValueError("Expected issue and acceptance to establish the active membership")
    if query.policy == "CrossWorkspace":
        if (
            role == 1
            or workspace == channel % scope.workspaces
            or graph[3] != replace(accepted, grants=(grant,))
        ):
            raise ValueError("Expected an ordinary grant outside the invitation workspace")
        return ("issue", "accept", "grantOrdinary")
    approved = replace(accepted, delegated=(user, channel), reviewed=(user, channel))
    if (
        role != 1
        or workspace != channel % scope.workspaces
        or graph[4:] != [approved, replace(approved, grants=(grant,))]
    ):
        raise ValueError("Expected two matching approvals followed by a local promotion")
    if graph[3] == replace(accepted, delegated=(user, channel)):
        approvals = ("delegate", "review")
    elif graph[3] == replace(accepted, reviewed=(user, channel)):
        approvals = ("review", "delegate")
    else:
        raise ValueError("The first approval did not match the promoted grant")
    return ("issue", "accept", *approvals, "promote")

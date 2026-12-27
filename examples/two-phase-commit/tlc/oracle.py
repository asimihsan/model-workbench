"""Compare a TLC 1.8.0 graph dump with the finite Workbench 2PC semantics."""

import json
import re
from collections import deque
from collections.abc import Iterator
from dataclasses import dataclass, replace
from pathlib import Path
from typing import NotRequired, TypedDict


@dataclass(frozen=True)
class State:
    participants: tuple[str, ...]
    manager: str = "init"
    sent: frozenset[int] = frozenset()
    received: frozenset[int] = frozenset()
    commit: bool = False
    abort: bool = False


@dataclass(frozen=True)
class Action:
    name: str
    participant: int | None = None


type Edge = tuple[State, Action, State]


class TlcState(TypedDict):
    rmState: dict[str, str]
    tmState: str
    tmPrepared: list[str]
    msgs: list[dict[str, str]]


class TlcAction(TypedDict):
    name: str
    context: NotRequired[dict[str, str]]


type TlcNumberedState = tuple[int, TlcState]
type TlcStep = tuple[TlcNumberedState, TlcAction, TlcNumberedState]


class TlcTrace(TypedDict):
    state: list[TlcNumberedState]
    action: list[TlcStep]


NAMES = {
    "TMCommit": "decideCommit",
    "TMAbort": "decideAbort",
    "RMPrepare": "prepare",
    "RMChooseToAbort": "abort",
    "TMRcvPrepared": "receivePrepared",
    "RMRcvCommitMsg": "commit",
    "RMRcvAbortMsg": "abort",
    "Timeout": "timeout",
}


def change(state: State, index: int, value: str) -> State:
    positions = (*state.participants[:index], value, *state.participants[index + 1 :])
    return replace(state, participants=positions)


def successors(state: State, broken: bool) -> Iterator[tuple[Action, State]]:
    for index, status in enumerate(state.participants):
        if status == "working":
            yield (
                Action("prepare", index),
                replace(change(state, index, "prepared"), sent=state.sent | {index}),
            )
        if state.manager == "init" and index in state.sent:
            yield (
                Action("receivePrepared", index),
                replace(state, received=state.received | {index}),
            )
        if status == "working" or state.abort:
            yield Action("abort", index), change(state, index, "aborted")
        if state.commit:
            yield Action("commit", index), change(state, index, "committed")
        if broken and status == "prepared":
            yield Action("timeout", index), change(state, index, "aborted")
    if state.manager == "init":
        yield Action("decideAbort"), replace(state, manager="aborted", abort=True)
        if len(state.received) == len(state.participants):
            yield (
                Action("decideCommit"),
                replace(state, manager="committed", commit=True),
            )


def workbench_graph(count: int, broken: bool) -> tuple[dict[State, int], set[Edge]]:
    initial = State(("working",) * count)
    depths: dict[State, int] = {initial: 0}
    outgoing = deque([initial])
    edges: set[Edge] = set()
    while outgoing:
        origin = outgoing.popleft()
        for action, target in successors(origin, broken):
            edges.add((origin, action, target))
            if target not in depths:
                depths[target] = depths[origin] + 1
                outgoing.append(target)
    return depths, edges


def dot_set(text: str, pattern: str) -> list[str]:
    items = [match.group() for match in re.finditer(pattern, text)]
    if (
        not text.startswith("{")
        or not text.endswith("}")
        or text[1:-1].strip() != ", ".join(items)
        or len(set(items)) != len(items)
    ):
        raise ValueError(f"Unexpected TLC graph set: {text}")
    return items


def decode_state(text: str, count: int) -> State:
    prefix, *rows = re.split(r"(?m)^/\\ ", text)
    if prefix or len(rows) != 4:
        raise ValueError("Unexpected TLC graph state fields")
    fields = dict(" ".join(row.split()).split(" = ", 1) for row in rows)
    if fields.keys() != {"msgs", "rmState", "tmState", "tmPrepared"}:
        raise ValueError("Unexpected TLC graph state fields")
    function = fields["rmState"]
    if not function.startswith("(") or not function.endswith(")"):
        raise ValueError("Unexpected TLC graph participant mapping")
    members: dict[str, str] = {}
    for row in function[1:-1].strip().split(" @@ "):
        member, phase = row.split(" :> ", 1)
        if member in members:
            raise ValueError("Repeated participant in TLC graph")
        members[member] = json.loads(phase)
    messages = dot_set(
        fields["msgs"], r'\[type \|-> (?:"Commit"|"Abort"|"Prepared", rm \|-> r\d+)\]'
    )
    decoded_messages = []
    for message in messages:
        if match := re.fullmatch(r'\[type \|-> "Prepared", rm \|-> (r\d+)\]', message):
            decoded_messages.append({"type": "Prepared", "rm": match[1]})
        else:
            decoded_messages.append({"type": json.loads(message.removeprefix("[type |-> ")[:-1])})
    return tlc_trace_state(
        {
            "rmState": members,
            "tmState": json.loads(fields["tmState"]),
            "tmPrepared": dot_set(fields["tmPrepared"], r"r\d+"),
            "msgs": decoded_messages,
        },
        count,
    )


def tlc_graph(path: Path, count: int) -> tuple[set[State], set[Edge]]:
    nodes: dict[str, State] = {}
    written_edges: list[tuple[str, str, str]] = []
    quoted = r'"(?:\\.|[^"\\])*"'
    vertex = re.compile(rf"(-?\d+) \[label=({quoted}),(?:style = filled|tooltip={quoted})\];?")
    for row in path.read_text().splitlines():
        line = row.strip()
        if match := vertex.fullmatch(line):
            identity, label = match.groups()
            state = decode_state(json.loads(label), count)
            if identity in nodes and nodes[identity] != state:
                raise ValueError("TLC vertex identity maps to two states")
            nodes[identity] = state
        elif match := re.fullmatch(r'(-?\d+) -> (-?\d+) \[label="([^"]+)"(?:,[^\]]*)?\];?', line):
            written_edges.append((match[1], match[2], match[3]))
        elif re.match(r"^-?\d", line):
            raise ValueError(f"Unexpected TLC graph row: {line}")
    edges: set[Edge] = set()
    for source, target, label in written_edges:
        match = re.fullmatch(r"(\w+)(?:\(r(\d+)\))?", label)
        if match is None or match[1] not in NAMES:
            raise ValueError(f"Unexpected TLC transition label: {label}")
        action = Action(NAMES[match[1]], None if match[2] is None else int(match[2]))
        edges.add((nodes[source], action, nodes[target]))
    return set(nodes.values()), edges


def witness_length(log: Path, invariant: str) -> int:
    content = log.read_text()
    states = re.findall(r"(?m)^State (\d+): ", content)
    if f"Invariant {invariant} is violated." not in content or len(states) < 2:
        raise ValueError(f"Expected TLC witness for {invariant}")
    if list(map(int, states)) != list(range(1, len(states) + 1)):
        raise ValueError("TLC witness states are not consecutive")
    return len(states) - 1


def verify_target(state: State, broken: bool) -> None:
    participants = set(state.participants)
    reached = {"committed", "aborted"} <= participants if broken else participants == {"committed"}
    if not reached:
        raise ValueError("Witness does not reach the corresponding target")


def tlc_member(value: str) -> int:
    match = re.fullmatch(r"r(0|[1-9][0-9]*)", value)
    if match is None:
        raise ValueError(f"Unexpected TLC participant: {value}")
    return int(match[1])


def tlc_trace_state(value: TlcState, count: int) -> State:
    members = value["rmState"]
    if members.keys() != {f"r{i}" for i in range(count)}:
        raise ValueError("Unexpected participant identities in TLC witness")
    messages: set[str] = set()
    sent: set[int] = set()
    for message in value["msgs"]:
        kind = message["type"]
        if kind == "Prepared" and message.keys() == {"type", "rm"}:
            sent.add(tlc_member(message["rm"]))
        elif kind in {"Commit", "Abort"} and message.keys() == {"type"}:
            messages.add(kind)
        else:
            raise ValueError(f"Unexpected message in TLC witness: {message}")
    return State(
        tuple(members[f"r{i}"] for i in range(count)),
        value["tmState"],
        frozenset(sent),
        frozenset(map(tlc_member, value["tmPrepared"])),
        "Commit" in messages,
        "Abort" in messages,
    )


def verify_tlc_witness(path: Path, edges: set[Edge], count: int, broken: bool, length: int) -> None:
    trace: TlcTrace = json.loads(path.read_text())["counterexample"]
    states = trace["state"]
    steps = trace["action"]
    if len(steps) != length or [row[0] for row in states] != list(range(1, length + 2)):
        raise ValueError("TLC JSON witness length or state order differs from its log")
    decoded = [tlc_trace_state(row[1], count) for row in states]
    if decoded[0] != State(("working",) * count):
        raise ValueError("TLC witness does not begin in the expected initial state")
    for index, (source, step, target) in enumerate(steps):
        if source != states[index] or target != states[index + 1]:
            raise ValueError("TLC witness endpoints disagree with its state sequence")
        name = step["name"]
        context = step.get("context", {})
        argument = "manager" if name == "Timeout" else "rm"
        participant = None if not context else tlc_member(context[argument])
        action = Action(NAMES[name], participant)
        if (decoded[index], action, decoded[index + 1]) not in edges:
            raise ValueError(f"TLC witness transition is absent in the oracle: {action}")
    verify_target(decoded[-1], broken)


def verified_graph(output: Path, count: int, broken: bool) -> tuple[int, set[Edge], int]:
    depths, edges = workbench_graph(count, broken)
    scenario = "BrokenGraph" if broken else "Safe"
    states, tlc_edges = tlc_graph(output / f"{scenario}-{count}.dot", count)
    if states != depths.keys() or tlc_edges != edges:
        raise ValueError(
            f"{count} {scenario}: {len(states ^ depths.keys())} different states, "
            f"{len(tlc_edges ^ edges)} different normalized edges"
        )
    failures = [
        depth
        for state, depth in depths.items()
        if {"committed", "aborted"} <= set(state.participants)
    ]
    if broken:
        minimum = min(failures)
        label = f"BrokenCheck-{count}"
        invariant = "Consistent"
    else:
        if failures:
            raise ValueError("The reference model admits an inconsistent safe state")
        minimum = min(
            depth for state, depth in depths.items() if set(state.participants) == {"committed"}
        )
        label = f"CommitWitness-{count}"
        invariant = "BeforeAllCommitted"
    if witness_length(output / f"{label}.log", invariant) != minimum:
        raise ValueError(f"TLC did not find the shortest witness for {label}")
    verify_tlc_witness(output / f"{label}.json", edges, count, broken, minimum)
    return len(states), edges, minimum

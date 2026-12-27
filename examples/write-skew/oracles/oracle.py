"""Compare the finite WriteSkew models after collecting TLC and Workbench outputs."""

from __future__ import annotations

import json
import re
from collections import deque
from dataclasses import dataclass, replace
from pathlib import Path
from typing import TypedDict

WORKERS = ("Ada", "Ben")
POLICIES = ("Snapshot", "ReadValidated")
QUOTED = r'"(?:[^"\\]|\\.)*"'
NODE = re.compile(rf"(-?\d+) \[label=({QUOTED}),(?:style = filled|tooltip={QUOTED})\];?")
DOT_EDGE = re.compile(rf"(-?\d+) -> (-?\d+) \[label=({QUOTED})(?:,[^\]]*)?\];?")
ACTION = re.compile(r'^(Begin|Commit|Abort)\("(Ada|Ben)"\)$')
MAP = re.compile(r"^/\\ (\w+) = \[Ada \|-> (.+), Ben \|-> (.+)\]$")


@dataclass(frozen=True)
class Worker:
    online: bool = True
    saw_online: bool = False
    phase: str = "Idle"


type State = tuple[Worker, Worker]
type Edge = tuple[State, str, str, State]
INITIAL = (Worker(), Worker())


def successors(state: State, validate: bool) -> list[Edge]:
    edges = []
    for index, label in enumerate(WORKERS):
        worker, other = state[index], state[1 - index]
        if worker.phase == "Idle":
            action = "begin"
            updated = replace(worker, phase="Reading", saw_online=other.online)
        elif worker.phase != "Reading":
            continue
        elif worker.saw_online and (not validate or other.online):
            action = "commit"
            updated = replace(worker, phase="Committed", online=False)
        else:
            action = "abort"
            updated = replace(worker, phase="Aborted")
        dest = (updated, other) if index == 0 else (other, updated)
        edges.append((state, action, label, dest))
    return edges


def graph(validate: bool) -> tuple[dict[State, int], set[Edge]]:
    pending = deque([INITIAL])
    depth: dict[State, int] = {INITIAL: 0}
    edges: set[Edge] = set()
    while pending:
        state = pending.popleft()
        for edge in successors(state, validate):
            edges.add(edge)
            dest = edge[-1]
            if dest not in depth:
                depth[dest] = depth[state] + 1
                pending.append(dest)
    return depth, edges


def parse_dot(path: Path) -> tuple[set[State], set[Edge]]:
    by_id: dict[str, State] = {}
    links: list[tuple[str, str, str, str]] = []
    for row in path.read_text().splitlines():
        line = row.strip()
        if node := NODE.fullmatch(line):
            fields: dict[str, tuple[str, str]] = {}
            for term in json.loads(node[2]).splitlines():
                field = MAP.fullmatch(term)
                if field is None or field[1] in fields:
                    raise ValueError("Malformed write-skew state field")
                fields[field[1]] = field[2], field[3]
            if fields.keys() != {"online", "sawOnline", "phase"}:
                raise ValueError("Unexpected write-skew state fields")
            ada, ben = (
                Worker(
                    online={"TRUE": True, "FALSE": False}[fields["online"][i]],
                    saw_online={"TRUE": True, "FALSE": False}[fields["sawOnline"][i]],
                    phase=json.loads(fields["phase"][i]),
                )
                for i in range(2)
            )
            state = (ada, ben)
            if node[1] in by_id and by_id[node[1]] != state:
                raise ValueError("TLC vertex identity maps to two states")
            by_id[node[1]] = state
        elif link := DOT_EDGE.fullmatch(line):
            action = ACTION.fullmatch(json.loads(link[3]))
            if action is None:
                raise ValueError(f"Malformed write-skew action: {line}")
            links.append((link[1], action[1].lower(), action[2], link[2]))
        elif re.match(r"^-?\d", line):
            raise ValueError(f"Malformed write-skew graph row: {line}")
    return set(by_id.values()), {
        (by_id[src], action, worker, by_id[dest]) for src, action, worker, dest in links
    }


@dataclass(frozen=True)
class Witness:
    initial: State
    steps: tuple[Edge, ...]

    def check(self, graph_edges: set[Edge], depth: dict[State, int]) -> State:
        at = self.initial
        if at != INITIAL:
            raise ValueError("Witness initial state differs from the oracle")
        for edge in self.steps:
            if edge[0] != at or edge not in graph_edges:
                raise ValueError(f"Witness edge absent in oracle: {edge[1:3]}")
            at = edge[-1]
        if depth[at] != len(self.steps):
            raise ValueError("Witness is not shortest to its destination")
        return at


class TlcState(TypedDict):
    online: dict[str, bool]
    sawOnline: dict[str, bool]
    phase: dict[str, str]


def decode_tlc_state(row: tuple[int, TlcState]) -> tuple[int, State]:
    index, state = row
    if type(index) is not int or state.keys() != {"online", "sawOnline", "phase"}:
        raise ValueError("Malformed TLC witness state")
    online, saw_online, phase = state["online"], state["sawOnline"], state["phase"]
    if not (online.keys() == saw_online.keys() == phase.keys() == set(WORKERS)):
        raise ValueError("Malformed TLC worker keys")
    if any(type(value) is not bool for value in (*online.values(), *saw_online.values())):
        raise ValueError("Non-Boolean value in TLC witness")
    if any(value not in ("Idle", "Reading", "Committed", "Aborted") for value in phase.values()):
        raise ValueError("Unexpected phase in TLC witness")
    ada, ben = (Worker(online[w], saw_online[w], phase[w]) for w in WORKERS)
    return index, (ada, ben)


def tlc_witness(path: Path) -> Witness:
    trace = json.loads(path.read_text())["counterexample"]
    states = [decode_tlc_state(row) for row in trace["state"]]
    actions = trace["action"]
    if len(states) != len(actions) + 1 or [i for i, _ in states] != list(range(1, len(states) + 1)):
        raise ValueError("TLC witness has inconsistent state numbering")
    steps: list[Edge] = []
    for index, (src, action, dest) in enumerate(actions):
        if decode_tlc_state(src) != states[index] or decode_tlc_state(dest) != states[index + 1]:
            raise ValueError("TLC witness endpoints disagree with its state sequence")
        steps.append(
            (states[index][1], action["name"].lower(), action["context"]["w"], states[index + 1][1])
        )
    return Witness(states[0][1], tuple(steps))

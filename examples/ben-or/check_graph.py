"""Compare each labeled one-round state graph to independent five-sender views."""

import hashlib
import sys
from collections.abc import Iterator

from check_one_round import FULL_CASES, require
from receive_oracle import Graph, Message, Policy, State, initial, successors


def key(state: State) -> str:
    sent = (None, "proposed", Message.UNCERTAIN, Message.ZERO, Message.ONE)
    decisions = (None, Message.ZERO, Message.ONE)
    return "".join(str(sent.index(item)) for item in state[0]) + "".join(
        str(decisions.index(value)) for value in state[1]
    )


def graph(policy: Policy, ones: frozenset[str]) -> tuple[int, int, str]:
    pending = [initial()]
    seen: set[State] = set()
    rows = [f"I {key(initial())}\n"]
    while pending:
        state = pending.pop()
        if state in seen:
            continue
        seen.add(state)
        source = key(state)
        properties = Graph()
        properties.inspect(state, policy, ones)
        flags = (
            not properties.disagreements,
            not properties.invalid,
            properties.someone,
            properties.everyone,
        )
        bits = "".join(str(int(flag)) for flag in flags)
        rows.append(f"S {source} {bits}\n")
        for (action, replica), target in successors(state, policy, ones).items():
            rows.append(f"E {source} {action} {replica} {key(target)}\n")
            pending.append(target)
    digest = hashlib.sha256("".join(sorted(rows)).encode("ascii")).hexdigest()
    return len(seen), len(rows) - len(seen) - 1, digest


def inventory() -> Iterator[tuple[str, int, Policy, frozenset[str]]]:
    for case in FULL_CASES:
        if case.property != "Agreement":
            continue
        correct = sorted(set("ABCDEF") - case.policy.faulty)
        for mask in range(1 << len(correct)):
            ones = frozenset(name for bit, name in enumerate(correct) if mask & (1 << bit))
            yield case.scenario, mask, case.policy, ones


def check(lines: list[str]) -> None:
    cases = list(inventory())
    require(len(cases) == 144, "Incomplete honest input inventory")
    actual = [line.rstrip("\n") for line in lines if line.startswith("BEN2 ")]
    require(len(actual) == len(cases), "Missing or extra graph rows")
    total_states = total_edges = 0
    for line, (scenario, mask, policy, ones) in zip(actual, cases, strict=True):
        states, edges, digest = graph(policy, ones)
        faulty = "".join(sorted(policy.faulty))
        votes = "".join(sorted(ones)) or "-"
        flags = (
            f"{int(policy.endorse == 4)}{int(policy.decide == 4)}{int(policy.decisions_enabled)}"
        )
        expected = f"BEN2 {scenario} {mask} {faulty} {votes} {flags} {states} {edges} {digest}"
        require(line == expected, f"One-round graph differs: expected {expected}, got {line}")
        total_states += states
        total_edges += edges
    print(f"Verified {len(actual)} input graphs, {total_states} states, {total_edges} named edges")


if __name__ == "__main__":
    check(sys.stdin.readlines())

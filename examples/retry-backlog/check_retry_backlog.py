"""Exhaustive independent oracle for the two-slot retry queue."""

from collections import deque
from collections.abc import Iterable, Iterator
from itertools import combinations

State = tuple[str, bool, bool, bool]
Graph = dict[State, dict[str, State]]
INITIAL: State = ("rr", False, False, False)


def moves(state: State, reservation: bool) -> Iterator[tuple[str, State]]:
    queue, cleared, admitted, completed = state
    if not cleared:
        yield "clearOverload", (queue, True, admitted, completed)
        return
    if len(queue) < 2 and (not reservation or admitted or not queue):
        yield "enqueueRetry", (queue + "r", cleared, admitted, completed)
    if not admitted:
        yield "admit", (queue + "f", cleared, True, completed) if len(queue) < 2 else state
    if queue:
        yield "serve", (queue[1:], cleared, admitted, completed or queue[0] == "f")


def graph(reservation: bool) -> Graph:
    outgoing: Graph = {}
    pending = deque([INITIAL])
    while pending:
        source = pending.popleft()
        if source in outgoing:
            continue
        outgoing[source] = dict(moves(source, reservation))
        pending.extend(outgoing[source].values())
    return outgoing


def starvation_support(outgoing: Graph, strong_admission: bool) -> set[State] | None:
    waiting = [state for state in outgoing if state[1] and not state[3]]
    for size in range(1, len(waiting) + 1):
        for vertices in combinations(waiting, size):
            support = set(vertices)
            for start in vertices:
                reached = {start}
                pending = deque([start])
                while pending:
                    for target in outgoing[pending.popleft()].values():
                        if target in support and target not in reached:
                            reached.add(target)
                            pending.append(target)
                if reached != support:
                    break
            else:
                for action in ("serve", "admit"):
                    changing = [
                        target
                        for state in vertices
                        if (target := outgoing[state].get(action)) is not None and target != state
                    ]
                    required = (
                        bool(changing)
                        if action == "admit" and strong_admission
                        else len(changing) == size
                    )
                    if required and not any(target in support for target in changing):
                        break
                else:
                    return support
    return None


def loop_evidence(
    outgoing: Graph, cycle: Iterable[tuple[State, str, State]], action: str
) -> tuple[int, int, int]:
    enabled = 0
    named_changes = 0
    satisfying_pairs = 0
    for source, taken, target in cycle:
        assert outgoing[source][taken] == target
        action_target = outgoing[source].get(action)
        enabled += action_target is not None and action_target != source
        named_changes += taken == action and source != target
        satisfying_pairs += action_target == target and source != target
    return enabled, named_changes, satisfying_pairs


def verify() -> None:
    original, reserved = graph(False), graph(True)
    for outgoing in (original, reserved):
        assert all(not state[3] or state[2] for state in outgoing)
        assert any(state[3] for state in outgoing)
    assert starvation_support(original, False)
    assert starvation_support(original, True) is None
    assert starvation_support(reserved, False) is None

    # Completion is never read by queue guards or updates. Erasing the
    # marker leaves every service step intact, including serving fresh work.
    def unmarked(state: State) -> State:
        return state[0], state[1], state[2], False

    broken = {
        unmarked(source): {action: unmarked(target) for action, target in edges.items()}
        for source, edges in reserved.items()
    }
    assert len(broken) == len(reserved)  # No distinct queue states were merged.
    assert all(not state[3] or state[2] for state in broken)
    assert not any(state[3] for state in broken)
    assert broken[("f", True, True, False)]["serve"] == ("", True, True, False)
    assert starvation_support(broken, False)

    full = original[INITIAL]["clearOverload"]
    partial = original[full]["serve"]
    assert original[partial]["enqueueRetry"] == full
    assert original[full]["admit"] == full and original[partial]["admit"] != partial
    assert reserved[full]["serve"] == partial and "enqueueRetry" not in reserved[partial]

    # The selected loop includes an admission attempt on a full queue.
    cycle = [
        (full, "admit", full),
        (full, "serve", partial),
        (partial, "enqueueRetry", full),
    ]
    assert loop_evidence(original, cycle, "admit") == (1, 0, 0)
    assert loop_evidence(original, cycle, "serve") == (3, 1, 1)
    # An alias can satisfy serve's state-pair obligation without calling serve.
    aliased = {**original, full: {**original[full], "serveAlias": partial}}
    alias_cycle = [cycle[0], (full, "serveAlias", partial), cycle[2]]
    assert loop_evidence(aliased, alias_cycle, "serve") == (3, 0, 1)
    assert [(len(g), sum(map(len, g.values()))) for g in (original, reserved)] == [
        (10, 16),
        (10, 15),
    ]
    print("Retry backlog oracle checked 10 states in each policy and the three-position loop")


if __name__ == "__main__":
    verify()

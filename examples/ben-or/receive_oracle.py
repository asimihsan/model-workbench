"""Independent reference for the six-replica, one-round Ben-Or example."""

from collections import deque
from dataclasses import dataclass
from enum import Enum
from functools import cache
from itertools import combinations, product


class Message(Enum):
    ZERO = "zero"
    ONE = "one"
    UNCERTAIN = "uncertain"


NODES = "ABCDEF"
type Phase = Message | str | None
type State = tuple[tuple[Phase, ...], tuple[Message | None, ...]]
type Command = tuple[str, str]
type ReceiveView = tuple[tuple[str, Message], ...]


@dataclass(frozen=True)
class Policy:
    faulty: frozenset[str]
    endorse: int = 4
    decide: int = 4
    decisions_enabled: bool = True

    def __post_init__(self) -> None:
        if not self.faulty <= set(NODES) or len(self.faulty) > 2:
            msg = "Select at most two faulty replicas from A through F"
            raise ValueError(msg)
        if self.endorse not in (3, 4) or self.decide not in (3, 4):
            msg = "The example supports thresholds of three and four"
            raise ValueError(msg)


@cache
def receive_views(
    options: tuple[tuple[Message, ...], ...],
    quorum: int,
) -> frozenset[ReceiveView]:
    """Choose sender identities first, then one available message per sender."""
    return frozenset(
        tuple((NODES[sender], message) for sender, message in zip(senders, messages, strict=True))
        for senders in combinations(range(len(options)), quorum)
        for messages in product(*(options[sender] for sender in senders))
    )


def proposal_outcome(view: ReceiveView, threshold: int) -> Message:
    for value in (Message.ZERO, Message.ONE):
        if sum(message == value for _, message in view) >= threshold:
            return value
    return Message.UNCERTAIN


@cache
def proposal_outputs(
    options: tuple[tuple[Message, ...], ...], threshold: int
) -> frozenset[Message]:
    return frozenset(proposal_outcome(view, threshold) for view in receive_views(options, 5))


@cache
def decision_outputs(
    options: tuple[tuple[Message, ...], ...], threshold: int
) -> frozenset[Message]:
    return frozenset(
        value
        for view in receive_views(options, 5)
        for value in (Message.ZERO, Message.ONE)
        if sum(message == value for _, message in view) >= threshold
    )


def initial() -> State:
    return ((None,) * len(NODES), (None,) * len(NODES))


def replace[T](values: tuple[T, ...], index: int, value: T) -> tuple[T, ...]:
    return (*values[:index], value, *values[index + 1 :])


def successors(state: State, policy: Policy, ones: frozenset[str]) -> dict[Command, State]:
    phases, decisions = state
    proposals = tuple(
        (Message.ZERO, Message.ONE)
        if node in policy.faulty
        else ()
        if phase is None
        else (Message.ONE if node in ones else Message.ZERO,)
        for node, phase in zip(NODES, phases, strict=True)
    )
    responses = tuple(
        tuple(Message) if node in policy.faulty else (phase,) if isinstance(phase, Message) else ()
        for node, phase in zip(NODES, phases, strict=True)
    )
    endorsements = proposal_outputs(proposals, policy.endorse)
    possible_decisions = (
        decision_outputs(responses, policy.decide) if policy.decisions_enabled else frozenset()
    )

    edges: dict[Command, State] = {}
    for index, (node, phase) in enumerate(zip(NODES, phases, strict=True)):
        if node in policy.faulty:
            continue
        if phase is None:
            edges["propose", node] = replace(phases, index, "proposed"), decisions
        elif phase == "proposed":
            for name, value in (
                ("endorseZero", Message.ZERO),
                ("endorseOne", Message.ONE),
                ("unsure", Message.UNCERTAIN),
            ):
                if value in endorsements:
                    edges[name, node] = replace(phases, index, value), decisions
        elif decisions[index] is None:
            for name, value in (("decideZero", Message.ZERO), ("decideOne", Message.ONE)):
                if value in possible_decisions:
                    edges[name, node] = phases, replace(decisions, index, value)
    return edges


@dataclass
class Graph:
    states: int = 0
    edges: int = 0
    disagreements: int = 0
    invalid: int = 0
    someone: bool = False
    everyone: bool = False

    def inspect(self, state: State, policy: Policy, ones: frozenset[str]) -> None:
        replies = set(state[1])
        self.disagreements += int({Message.ZERO, Message.ONE}.issubset(replies))
        if not ones:
            self.invalid += int(Message.ONE in replies)
        elif ones == set(NODES) - policy.faulty:
            self.invalid += int(Message.ZERO in replies)
        self.someone |= any(reply is not None for reply in state[1])
        self.everyone |= all(
            reply is not None or node in policy.faulty
            for node, reply in zip(NODES, state[1], strict=True)
        )


def explore(policy: Policy, ones: frozenset[str]) -> Graph:
    if not ones <= set(NODES) - policy.faulty:
        msg = "Initial honest inputs include an unknown or faulty replica"
        raise ValueError(msg)
    seen = {initial()}
    pending = deque(seen)
    graph = Graph()
    while pending:
        state = pending.popleft()
        graph.inspect(state, policy, ones)
        edges = successors(state, policy, ones)
        graph.edges += len(edges)
        for target in edges.values():
            if target not in seen:
                seen.add(target)
                pending.append(target)
    graph.states = len(seen)
    return graph


def check_receive_boundaries() -> None:
    zero = (Message.ZERO,)
    one = (Message.ONE,)
    uncertain = (Message.UNCERTAIN,)
    equivocal = (Message.ZERO, Message.ONE)
    five_available = (zero, zero, one, one, (), equivocal)
    views = receive_views(five_available, 5)

    # F can supply different messages to two recipients. It contributes one
    # message to each view, and the unavailable sender E contributes none.
    assert views == frozenset(
        (
            ("A", Message.ZERO),
            ("B", Message.ZERO),
            ("C", Message.ONE),
            ("D", Message.ONE),
            ("F", response),
        )
        for response in equivocal
    )
    assert proposal_outputs(five_available, 4) == {Message.UNCERTAIN}
    assert proposal_outputs(five_available, 3) == {Message.ZERO, Message.ONE}
    assert decision_outputs((zero, zero, zero, uncertain, uncertain, ()), 3) == {Message.ZERO}
    assert decision_outputs((zero, zero, zero, uncertain, uncertain, ()), 4) == set()
    assert decision_outputs((zero, zero, zero, uncertain, (), ()), 3) == set()


def main() -> None:
    check_receive_boundaries()
    # Independent regression expectations from complete concrete receive-view graphs.
    cases = (
        ("baseline", Policy(frozenset("F")), (32, 48588, 159730, 0, 0, 32, 32)),
        ("early endorsement", Policy(frozenset("F"), endorse=3), (32, 59148, 192060, 0, 0, 32, 32)),
        ("early decision", Policy(frozenset("F"), decide=3), (32, 78588, 262090, 0, 0, 32, 32)),
        ("both thresholds", Policy(frozenset("F"), 3, 3), (32, 220348, 816220, 20, 0, 32, 32)),
        ("two faults", Policy(frozenset("EF")), (16, 18904, 54176, 6, 0, 16, 16)),
        (
            "disabled decisions",
            Policy(frozenset("F"), decisions_enabled=False),
            (32, 15946, 54460, 0, 0, 0, 0),
        ),
    )
    for name, policy, expected in cases:
        honest = [node for node in NODES if node not in policy.faulty]
        graphs = []
        for inputs in product((False, True), repeat=len(honest)):
            ones = frozenset(node for node, one in zip(honest, inputs, strict=True) if one)
            graph = explore(policy, ones)
            disagreement = (policy.endorse == policy.decide == 3 and len(ones) in (2, 3)) or (
                len(policy.faulty) == 2 and len(ones) == 2
            )
            if (
                bool(graph.disagreements) != disagreement
                or graph.invalid
                or graph.someone != policy.decisions_enabled
                or graph.everyone != policy.decisions_enabled
            ):
                msg = f"{name}, honest one inputs {sorted(ones)}: unexpected outcomes {graph}"
                raise AssertionError(msg)
            graphs.append(graph)
        actual = (
            len(graphs),
            sum(graph.states for graph in graphs),
            sum(graph.edges for graph in graphs),
            sum(graph.disagreements != 0 for graph in graphs),
            sum(graph.invalid != 0 for graph in graphs),
            sum(graph.someone for graph in graphs),
            sum(graph.everyone for graph in graphs),
        )
        if actual != expected:
            msg = f"{name}: expected {expected}, got {actual}"
            raise AssertionError(msg)
        print(name, *actual)


if __name__ == "__main__":
    main()

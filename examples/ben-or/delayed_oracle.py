"""Concrete sender and round identities for the delayed-vote experiment."""

from collections import Counter, deque
from dataclasses import dataclass, replace

from check_one_round import require

NODES = "ABCDE"
BITS = ("Zero", "One")
PENDING = "Pending"
UNKNOWN = "Uncertain"
type Call = tuple[str, ...]


@dataclass(frozen=True, order=True)
class Message:
    round: int
    sender: str
    value: str


@dataclass(frozen=True)
class State:
    proposals: tuple[Message, ...] = ()
    endorsements: tuple[Message, ...] = ()
    late: bool = False
    receipt: str = "Waiting"
    estimate: str = PENDING
    decision: str = PENDING


def counts(messages: tuple[Message, ...]) -> Counter[str]:
    require(len(messages) == len({m.sender for m in messages}) == 5, "Invalid sender set")
    return Counter(m.value for m in messages)


def endorse(messages: tuple[Message, ...]) -> str:
    value, votes = counts(messages).most_common(1)[0]
    return value if votes >= 4 else UNKNOWN


def choices(messages: tuple[Message, ...]) -> dict[str, str]:
    votes = counts(messages)
    for bit in BITS:
        if votes[bit] >= 2:
            return {bit: bit if votes[bit] >= 4 else PENDING}
    return dict.fromkeys(BITS, PENDING)


def first_round() -> tuple[Message, ...]:
    inputs = dict(zip(NODES, ("One", "One", "Zero", "Zero", "Zero"), strict=True))
    inputs["F"] = "Zero"
    replies = []
    for actor in NODES:
        senders = {"A": "ACDEF", "B": "BCDEF"}.get(actor, NODES)
        view = tuple(Message(1, s, inputs[s]) for s in senders)
        replies.append(Message(1, actor, endorse(view)))
    return tuple(replies)


FIRST = first_round()


def eligible(sent: tuple[Message, ...], free: int) -> str:
    remaining = [p for p in NODES if all(m.sender != p for m in sent)]
    ordered = [p for p in remaining if p in NODES[free:]]
    return "".join(p for p in remaining if p not in ordered[1:])


def successors(state: State, free: int, strict: bool) -> dict[Call, State]:
    result = {}
    for p in eligible(state.proposals, free):
        first = (
            (*FIRST[:4], Message(1, "F", "Zero"))
            if p == "A"
            else (*FIRST[1:], Message(1, "F", UNKNOWN))
        )
        for bit, decision in choices(first).items():
            require(decision == PENDING, "Unexpected first decision")
            sent = tuple(sorted((*state.proposals, Message(2, p, bit))))
            late = state.late or (p == "A" and len(state.endorsements) == 4)
            result["advance", p, bit] = replace(state, proposals=sent, late=late)

    for p in eligible(state.endorsements, free):
        view = (
            state.proposals
            if p == "A"
            else (*(m for m in state.proposals if m.sender != "A"), Message(2, "F", "Zero"))
        )
        if len(view) < 5:
            continue
        sent = tuple(sorted((*state.endorsements, Message(2, p, endorse(view)))))
        result["endorse", p] = replace(state, endorsements=sent)

    if state.receipt == "Waiting":
        inbox = {m.sender: m for m in (FIRST[0], *state.endorsements)}
        if strict:
            inbox = {sender: m for sender, m in inbox.items() if m.round == 2}
        if len(inbox) == 5:
            label = "Delayed" if state.late else "Timely"
            if any(m.round == 1 for m in inbox.values()):
                label = "Stale"
            for bit, decision in choices(tuple(inbox.values())).items():
                result["respond", bit] = replace(
                    state, receipt=label, estimate=bit, decision=decision
                )
    return result


def findings(state: State) -> set[str]:
    observed = set()
    if state.receipt == "Stale":
        observed.add("CurrentQuorum")
        if state.decision != PENDING:
            observed.add("PrematureDecision")
    if state.receipt == "Delayed" and state.decision != PENDING:
        observed.add("DelayedDecision")
    if state.decision not in (PENDING, state.estimate):
        observed.add("DecisionMatchesEstimate")
    if any(m.sender == "B" for m in state.endorsements) and all(
        m.sender != "A" for m in state.proposals
    ):
        observed.add("Overlap")
    return observed


def explore(free: int, strict: bool) -> tuple[int, int, dict[str, int]]:
    seen = {State()}
    queue = deque([(State(), 0)])
    first = {}
    edges = 0
    while queue:
        source, depth = queue.popleft()
        for name in findings(source):
            first.setdefault(name, depth)
        for dest in successors(source, free, strict).values():
            edges += 1
            if dest not in seen:
                seen.add(dest)
                queue.append((dest, depth + 1))
    return len(seen), edges, first

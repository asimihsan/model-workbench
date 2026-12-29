"""Enumerate local message histories independently of Workbench's round maps."""

from collections import Counter, deque
from dataclasses import dataclass

from check_one_round import require
from delayed_oracle import BITS, FIRST, NODES, UNKNOWN

# For each participant keep its alternating responses and endorsements.
# Completion of a response also sends a proposal if another round remains.
type History = tuple[tuple[str, ...], ...]
type Call = tuple[str, ...]
EMPTY: History = ((),) * 5
ACTIONS = ("finishFirst", "endorseSecond", "finishSecond", "endorseThird", "finishThird")
FIELDS = ("first", "sent2", "second", "sent3", "third")


@dataclass(frozen=True)
class Scope:
    rounds: int
    free: int
    threshold: int = 4


def view(history: History, actor: int, step: int) -> Counter[str] | None:
    # Sender identity is implicit in the index, including F at index five.
    if step == 0:
        messages = {m.sender: m.value for m in FIRST}
        messages.pop("E" if actor == 0 else "A")
        messages["F"] = "Zero" if actor == 0 else UNKNOWN
        return Counter(messages.values())
    senders = list(range(5))
    if step % 2 and actor != 0:
        senders.remove(0)
        senders.append(5)
    inbox = {}
    for sender in senders:
        if sender == 5:
            inbox[sender] = "Zero" if step == 1 else "One"
        elif len(history[sender]) < step:
            return None
        else:
            inbox[sender] = history[sender][step - 1]
    require(len(inbox) == 5, "Missing distinct sender")
    return Counter(inbox.values())


def successors(history: History, scope: Scope) -> dict[Call, History]:
    result = {}
    for actor, record in enumerate(history):
        step = len(record)
        if step == 2 * scope.rounds - 1:
            continue
        if any(len(history[prior]) <= step for prior in range(scope.free, actor)):
            continue
        votes = view(history, actor, step)
        if votes is None:
            continue
        if step % 2:
            choices = tuple(v for v in BITS if votes[v] >= 4) or (UNKNOWN,)
        else:
            choices = tuple(v for v in BITS if votes[v] >= 2) or BITS
        for vote in choices:
            call = (ACTIONS[step], NODES[actor])
            if step % 2 == 0:
                call += (vote,)
            result[call] = (*history[:actor], (*record, vote), *history[actor + 1 :])
    return result


def decisions(history: History, scope: Scope) -> dict[str, tuple[int, str]]:
    # Reconstruct the first committed decision from the actual receive history.
    result = {}
    for actor, record in enumerate(history):
        for step in range(0, len(record), 2):
            votes = view(history, actor, step)
            if votes is None:
                raise ValueError("Response without a complete inbox")
            if votes[record[step]] >= scope.threshold:
                result[NODES[actor]] = (step // 2 + 1, record[step])
                break
    return result


def observations(history: History, scope: Scope) -> set[str]:
    found = set()
    committed = decisions(history, scope)
    if len({v for _, v in committed.values()}) > 1:
        found.add("Agreement")
    if len(history[0]) >= 3 and history[0][2] == "One" and committed.get("A") == (1, "Zero"):
        inbox = view(history, 0, 2)
        if inbox is not None and inbox["One"] >= scope.threshold:
            found.add("KeptDecision")
    if len(history[0]) < 3 and len(history[1]) >= 4:
        found.add("Ahead")
    if (
        all(len(record) == 5 for record in history)
        and len(committed) == 5
        and any(r == 2 for r, _ in committed.values())
    ):
        found.add("Continued")
    return found


def explore(scope: Scope, limit: int) -> tuple[int, int, dict[str, int]]:
    seen = {EMPTY}
    queue = deque([(EMPTY, 0)])
    first = {}
    edges = 0
    while queue:
        state, depth = queue.popleft()
        for prop in observations(state, scope):
            first.setdefault(prop, depth)
        for dest in successors(state, scope).values():
            edges += 1
            if dest not in seen:
                require(len(seen) < limit, "Independent graph exceeds the oracle state limit")
                seen.add(dest)
                queue.append((dest, depth + 1))
    return len(seen), edges, first

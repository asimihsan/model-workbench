"""Independent receive-table and step semantics for the two-round example."""

from collections import Counter, deque
from dataclasses import dataclass, replace

NODES = "ABCDE"
VALUES = ("Zero", "One")
UNCERTAIN = "Uncertain"
type Votes = tuple[str, ...]
type Call = tuple[str, ...]


@dataclass(frozen=True)
class Setting:
    schedule: str
    endorse: int = 4
    decide: int = 4


@dataclass(frozen=True)
class State:
    round: int
    phase: str
    turn: str
    estimate: Votes
    endorsement: Votes
    decision: Votes
    repeated: bool = False


def initial(setting: Setting) -> State:
    estimate = ("One",) * 5 if setting.schedule == "Unanimous" else ("One", "One", *("Zero",) * 3)
    return State(1, "Proposals", "A", estimate, (UNCERTAIN,) * 5, (UNCERTAIN,) * 5)


def updated(votes: Votes, replica: str, value: str) -> Votes:
    return tuple(
        value if node == replica else previous for node, previous in zip(NODES, votes, strict=True)
    )


def proposal_view(setting: Setting, state: State) -> tuple[str, str | None]:
    if state.round == 2 or setting.schedule == "Unanimous":
        return NODES, None
    if setting.schedule == "LastResponder" and state.turn == "C":
        return "ACDEF", "Zero"
    if setting.schedule in ("DecisionPressure", "LastResponder"):
        return {"A": ("ACDEF", "Zero"), "B": ("BCDEF", "Zero")}.get(state.turn, (NODES, None))
    return ("ABDEF", "One") if state.turn in "DE" else (NODES, None)


def response_view(setting: Setting, state: State) -> tuple[str, str | None]:
    if state.round == 2 or setting.schedule == "Unanimous":
        return NODES, None
    if setting.schedule == "LastResponder":
        return ("ABCEF", "Zero") if state.turn == "E" else ("BCDEF", UNCERTAIN)
    if state.turn == "A":
        return "ABCDF", "Zero"
    return "BCDEF", "One" if setting.schedule == "EndorsementPressure" else UNCERTAIN


def receive(votes: Votes, view: tuple[str, str | None]) -> Counter[str]:
    senders, byzantine = view
    if len(senders) != 5 or len(set(senders)) != 5 or ("F" in senders) != (byzantine is not None):
        msg = f"Invalid receive view {view}"
        raise ValueError(msg)
    offered = dict(zip(NODES, votes, strict=True))
    if byzantine is not None:
        offered["F"] = byzantine
    return Counter(offered[sender] for sender in senders)


def edges(setting: Setting, state: State) -> dict[Call, State]:
    node = state.turn
    index = NODES.index(node)
    next_node = NODES[(index + 1) % len(NODES)]
    match state.phase:
        case "Proposals":
            phase = "Endorsements" if node == "E" else state.phase
            return {("broadcast", node): replace(state, turn=next_node, phase=phase)}
        case "Endorsements":
            votes = receive(state.estimate, proposal_view(setting, state))
            value = next((value for value in VALUES if votes[value] >= setting.endorse), UNCERTAIN)
            phase = "Responses" if node == "E" else state.phase
            next_node = "B" if state.round == 2 and node == "E" else next_node
            return {
                ("sendEndorsement", node): replace(
                    state,
                    endorsement=updated(state.endorsement, node, value),
                    turn=next_node,
                    phase=phase,
                )
            }
        case "Responses":
            return responses(setting, state)
        case "Finished":
            return {}
        case _:
            msg = f"Unknown phase {state.phase}"
            raise ValueError(msg)


def responses(setting: Setting, state: State) -> dict[Call, State]:
    votes = receive(state.endorsement, response_view(setting, state))
    decisions = [value for value in VALUES if votes[value] >= setting.decide]
    adopt = [value for value in VALUES if votes[value] >= 2]
    node = state.turn
    order = "ABCDE" if state.round == 1 else "BACDE"
    next_node = order[order.index(node) + 1] if node != "E" else "A"
    next_round = state.round + int(state.round == 1 and node == "E")
    next_phase = state.phase
    endorsement = state.endorsement
    if node == "E":
        next_phase = "Proposals" if state.round == 1 else "Finished"
        if state.round == 1:
            endorsement = (UNCERTAIN,) * 5
    return {
        ("respond", node, value): State(
            next_round,
            next_phase,
            next_node,
            updated(state.estimate, node, value),
            endorsement,
            updated(state.decision, node, value) if decisions else state.decision,
            state.repeated or (bool(decisions) and state.decision[NODES.index(node)] == value),
        )
        for value in decisions or adopt or VALUES
    }


@dataclass
class Census:
    states: int = 0
    named_edges: int = 0
    agreement: bool = True
    finality: bool = True
    schedule_integrity: bool = True
    someone_decides: bool = False
    first_round_decision: bool = False
    matching_repeat: bool = False
    next_estimates: int = 0
    completions: int = 0


def changes_decision(source: State, target: State) -> bool:
    return any(
        before != UNCERTAIN and before != after
        for before, after in zip(source.decision, target.decision, strict=True)
    )


def explore(setting: Setting) -> Census:
    seen = {initial(setting)}
    queue = deque(seen)
    result = Census()
    next_estimates: set[Votes] = set()
    while queue:
        source = queue.popleft()
        result.states += 1
        result.agreement &= not set(VALUES).issubset(source.decision)
        decided = any(value != UNCERTAIN for value in source.decision)
        result.someone_decides |= decided
        result.matching_repeat |= source.repeated
        if source.round == 2 and source.phase == "Proposals" and source.turn == "A":
            next_estimates.add(source.estimate)
        result.completions += int(source.phase == "Finished")
        result.schedule_integrity &= source.phase != "Finished" or source.round == 2
        for target in edges(setting, source).values():
            result.named_edges += 1
            result.first_round_decision |= source.round == 1 and any(
                value != UNCERTAIN for value in target.decision
            )
            result.finality &= not changes_decision(source, target)
            if target not in seen:
                seen.add(target)
                queue.append(target)
    result.next_estimates = len(next_estimates)
    return result

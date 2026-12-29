"""Teaching comments are rendered around exact canonical source lines.

They never change executable model bytes or the shared source budget.
"""

import json
import textwrap
from pathlib import Path

from catalog_schema import Catalog

NOTES: dict[str, dict[str, str]] = {
    "startup": {
        "sig Service": "A Service atom is an abstract identity, not a real process. The scenario chooses four of them.",
        "const depends: Rel<Service, Service>": "Configuration: (s,d) means s needs d running first. This graph stays fixed throughout an execution.",
        "fact Acyclic = acyclic(depends)": "Only DAG configurations are admitted. The checker does not infer this assumption from the real system.",
        "var started: Set<Service>": "State: this set changes after actions. Empty means no guarded-policy service is running.",
        "var unsafeStarted: Set<Service>": "A separate history for the unsafe control. Its actions cannot enable the guarded policy.",
        "init { started == {} and unsafeStarted == {} }": "The explorer starts both policy histories empty; it does not start from arbitrary running sets.",
        "fn ready(s: Service, running: Set<Service>): Bool =": "Every dependency of s must already be in this policy's running set. A service with no dependencies is ready.",
        "action start(s: Service) when": "One atomic modeled step. The guard decides whether start(s) is allowed; the body adds only s. Unwritten variables retain their values.",
        "action unsafeStart(s: Service) when not (s in unsafeStarted)": "The negative control omits the dependency guard. A short counterexample should expose why the guard matters.",
        "invariant RunningDependencies =": "A safety question: does this predicate hold in EVERY reachable state of the guarded history?",
        "predicate AllStarted = all s in Service: s in started": "A state predicate alone is not a progress claim. 'find reachable' asks whether some execution can reach it.",
        "temporal EventuallyStarted = always(true implies eventually(AllStarted))": "A response property: every allowed infinite execution must eventually have all services started. Finite successful traces alone cannot establish this.",
        "assume all s in Service: weak_fair(start(s))": "Scheduling assumption: a particular start(s) cannot stay continuously enabled forever without being taken. This is assumed, not implemented by the checker.",
        "scenario Unfair { scope Service = exactly 4 }": "Remove that scheduling assumption while keeping the same actions. An infinite stutter now witnesses failed completion.",
        "find instance HasDependency in Fair": "Search for a configuration, then save it. Pin that exact graph when comparing safety and progress.",
    },
    "fencing": {
        "enum Epoch { Zero, One, Two }": "Three ordered symbolic values: Zero is a sentinel; Alice uses One and Bob uses Two. No arithmetic or token wraparound is modeled.",
        "const policy: Policy": "A scenario fixes the resource policy for the entire execution. We compare policies without changing the safety obligation.",
        "var pending: Set<Client>": "At most one delayed write per client. Set membership abstracts delivery delay and reordering without modeling a clock.",
        "var stored: Epoch": "The resource's rejection threshold. It is durable in Safe, but a restart erases it in VolatileFence.",
        "var acknowledged: Epoch": "Persistent observer of the greatest explicitly acknowledged fence. Even a broken resource restart cannot erase the property being tested.",
        "var stale: Bool": "A sticky history flag: once any accepted write is older than acknowledged, NoStaleWrites stays false.",
        "fn accepts(c: Client): Bool =": "The lease-only control accepts every delivered token. Fenced policies compare the incoming token with stored.",
        "action grant() when lease == Expired { lease := New }": "A new lease permits Bob to publish. It does not update the resource threshold or acknowledged fence.",
        "action publish(c: Client) when not (c in pending) and": "Publishing and delivery are separate steps. Alice can act with obsolete knowledge; lease expiry does not revoke an already delayed request.",
        "action deliver(c: Client) when c in pending {": "All right-hand sides read the same PRE-step state. Acceptance, threshold update, applied token and stale detection occur atomically.",
        "action fence() when lease == New {": "This is the safety boundary: the resource atomically stores Two and acknowledges it. Older writes must be rejected after this event.",
        "action restart() when not restarted {": "At most one resource restart. The broken policy forgets stored, while acknowledged and stale survive in every scenario.",
        "invariant NoStaleWrites = not stale": "Universal safety over reachable states, with no fairness assumption. A violation needs only one permitted finite execution.",
        "predicate NewOwnerWrote = acknowledged == Two and applied == Two": "Positive reachability control: a newer owner can actually make progress. Safety is not achieved by forbidding all useful writes.",
        "predicate GrantAloneIsNotFence =": "The last applied value could predate the grant. Inspect a transition to establish when the write took effect.",
        "action invariant GrantBlocksFirstOldWrite =": "Challenge the grant alone. A change from Zero to One while the new lease is already in force demonstrates an old write after the grant.",
    },
    "flexible-paxos": {
        "enum Quorum { P1a, P1b, P2a, P2b }": "Four NAMED quorum slots: two for each phase. There are no proposers, messages, ballots or mutable execution states in this model.",
        "const members: Rel<Quorum, Acceptor>": "One bit for each of 4 x 4 slot/acceptor pairs. Structural search considers 2^16 candidate membership relations.",
        "fact Nonempty = all q in Quorum: any a in Acceptor: (q, a) in members": "Every slot must contain an acceptor. Facts restrict configurations before the query is evaluated.",
        "fact DistinctWithinPhase = different(P1a, P1b) and different(P2a, P2b)": "Two slots of the same phase must name different sets; identical sets across different phases remain allowed.",
        "predicate CrossPhase =": "Every phase-one set must overlap every phase-two set. This is a structural condition motivated by Flexible Paxos, not an executable consensus proof.",
        "predicate SamePhaseDisjoint =": "Ask whether same-phase overlap can be relaxed while every cross-phase pair still intersects.",
        "predicate SingleFailureAvailable =": "For EACH possible failed acceptor, at least one whole quorum in each phase must avoid it. This is availability of quorum sets, not eventual message delivery.",
        "scenario Permissive { bind requireCross = false }": "Control: admit all nonempty distinct-within-phase designs, including designs with bad cross-phase intersection.",
        "scenario Safe { bind requireCross = true }": "The scenario name means cross-intersection is required. It does not assert that every conceivable Paxos implementation is safe.",
    },
}


def annotated_source(root: Path, identifier: str) -> str:
    catalog: Catalog = json.loads((root / "examples/catalog.json").read_text())
    entry = next(item for item in catalog["examples"] if item["id"] == identifier)
    lines = (root / entry["source"]).read_text().splitlines()
    notes = NOTES[identifier]
    for anchor in notes:
        if sum(line.strip() == anchor for line in lines) != 1:
            raise ValueError(f"Teaching anchor must occur exactly once: {identifier}: {anchor}")
    rendered = []
    for line in lines:
        if note := notes.get(line.strip()):
            indent = line[: len(line) - len(line.lstrip())]
            rendered.extend(
                indent + "// " + part for part in textwrap.wrap(note, width=83 - len(indent))
            )
        rendered.append(line)
    return "\n".join(rendered) + "\n"

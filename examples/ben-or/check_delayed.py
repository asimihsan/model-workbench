"""Compare delayed-vote checks and shortest executions with explicit message histories."""

import argparse
import hashlib
import json
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from check_one_round import atom, fields, require
from delayed_oracle import NODES, PENDING, Message, State, explore, findings, successors

MODEL = Path(__file__).with_name("delayed_votes.model")
CASES = {
    "Checked": (
        2,
        True,
        {"Overlap": "found", "CurrentQuorum": "holds", "DelayedDecision": "found"},
    ),
    "MixedRounds": (
        2,
        False,
        {
            "CurrentQuorum": "violation",
            "PrematureDecision": "found",
            "DecisionMatchesEstimate": "holds",
        },
    ),
    "Ordered": (0, True, {"CurrentQuorum": "holds"}),
    "OrderedMixed": (0, False, {"CurrentQuorum": "holds"}),
    "Unordered": (5, True, {"CurrentQuorum": "holds"}),
}


def verify_state(items: list[dict[str, Any]], state: State) -> None:
    data = fields(items)
    require(
        set(data) == {"proposal", "endorsement", "lateA", "receipt", "estimateB", "decisionB"},
        "Unexpected state fields",
    )

    def check_votes(name: str, sent: tuple[Message, ...]) -> None:
        value = data[name]
        require(value["kind"] == "map" and len(value["value"]) == 6, "Wrong vote map")
        observed = {atom(p, "Replica"): atom(v, "Vote") for p, v in value["value"]}
        expected = dict.fromkeys(NODES + "F", PENDING)
        expected.update({m.sender: m.value for m in sent})
        require(observed == expected, "Changed vote")

    check_votes("proposal", state.proposals)
    check_votes("endorsement", state.endorsements)
    require(
        data["lateA"]["kind"] == "bool"
        and data["lateA"]["value"] is state.late
        and atom(data["receipt"], "Receipt") == state.receipt
        and atom(data["estimateB"], "Vote") == state.estimate
        and atom(data["decisionB"], "Vote") == state.decision,
        "Wrong response",
    )


def verify_identity(selection: dict[str, Any], scenario: str, prop: str) -> None:
    free, strict, _ = CASES[scenario]
    require(
        selection["model"] == "DelayedVotes"
        and selection["scenario"] == scenario
        and selection["property"] == prop,
        "Wrong selection",
    )
    settings = fields(selection["bindings"])
    members = settings["independent"]
    require(
        set(settings) == {"independent", "checkRound"}
        and settings["checkRound"]["kind"] == "bool"
        and settings["checkRound"]["value"] is strict
        and members["kind"] == "set"
        and sorted(atom(p, "Replica") for p in members["value"]) == list(NODES[:free]),
        "Wrong receiver or scheduler",
    )


def verify_steps(witness: dict[str, Any], scenario: str, prop: str, depth: int) -> None:
    free, strict, _ = CASES[scenario]
    current = State()
    verify_state(witness["initial"], current)
    require(len(witness["steps"]) == depth, "Expected a shortest execution")
    for step in witness["steps"]:
        action = step["action"]
        args = fields(step["arguments"])
        signature = {"advance": ("p", "v"), "endorse": ("p",), "respond": ("v",)}[action]
        require(set(args) == set(signature), "Wrong call arguments")
        call = (action, *(atom(args[k], "Replica" if k == "p" else "Vote") for k in signature))
        choices = successors(current, free, strict)
        require(call in choices, "Message prerequisites were not met")
        current = choices[call]
        verify_state(step["destination"], current)
    require(prop in findings(current), "Wrong terminal observation")


def verify(report: dict[str, Any], saved: tuple[Path, Path] | None = None) -> None:
    digest = hashlib.sha256(MODEL.read_bytes()).hexdigest()
    require(
        report["schema"] == "model-workbench/check-all/v2"
        and report["source_sha256"] == digest
        and report["diagnostic"] is None,
        "Wrong batch",
    )
    graphs = {name: explore(free, strict) for name, (free, strict, _) in CASES.items()}
    expected = {
        (name, prop): verdict
        for name, (_, _, queries) in CASES.items()
        for prop, verdict in queries.items()
    }
    histories = {}
    for row in report["rows"]:
        scenario, prop = row["query"]["scenario"], row["query"]["property"]
        verdict = expected.pop((scenario, prop))
        states, edges, first = graphs[scenario]
        result = row["result"]
        verify_identity(result["selection"], scenario, prop)
        require(
            result["source_sha256"] == digest
            and result["verdict"] == verdict
            and result["judgement"] == "met",
            "Wrong delayed-vote result",
        )
        evidence = result["evidence"]
        if verdict == "holds":
            stats = evidence["stats"]
            require(
                prop not in first
                and stats["states"] == str(states)
                and stats["named_edges"] == str(edges),
                "Wrong complete graph",
            )
            continue
        verify_steps(evidence["witness"], scenario, prop, first[prop])
        histories[prop] = evidence["witness"]["steps"]
        if saved is not None:
            cli, directory = saved
            path = directory / f"{scenario}-{prop}.trace.json"
            raw = path.read_bytes()
            payload = json.loads(raw)["payload"]
            verify_identity(payload, scenario, prop)
            require(
                row["trace"]["status"] == "saved"
                and row["trace"]["sha256"] == hashlib.sha256(raw).hexdigest()
                and payload["source_sha256"] == digest
                and payload["witness"] == evidence["witness"],
                "Wrong saved trace",
            )
            subprocess.run([cli, "replay", MODEL, path], check=True, timeout=30)
    require(not expected, "Missing delayed-vote checks")
    prefix = histories["PrematureDecision"][:-1]
    require(
        len(prefix) == 8 and histories["DelayedDecision"][:8] == prefix,
        "The two receivers did not encounter the same four current votes",
    )


def completion_boundary(cli: Path, batch: dict[str, Any]) -> None:
    # Derive the boundary from this build. A partial search can report
    # every state and named edge before paying for its last disabled action.
    (full,) = (row["result"] for row in batch["rows"] if row["query"]["scenario"] == "Unordered")
    work = int(full["evidence"]["stats"]["work"])
    for limit, code, verdict, judgement in (
        (work - 1, 3, "cutoff", "unresolved"),
        (work, 0, "holds", "met"),
    ):
        run = subprocess.run(
            [
                cli,
                "check",
                MODEL,
                "--scenario",
                "Unordered",
                "--property",
                "CurrentQuorum",
                "--json",
                "--solver",
                "exhaustive",
                "--work-limit",
                str(limit),
            ],
            check=False,
            stdout=subprocess.PIPE,
            timeout=60,
        )
        result = json.loads(run.stdout)["result"]
        verify_identity(result["selection"], "Unordered", "CurrentQuorum")
        require(
            run.returncode == code
            and result["verdict"] == verdict
            and result["judgement"] == judgement
            and result["source_sha256"] == batch["source_sha256"]
            and result["evidence"]["stats"]["work"] == str(limit)
            and result["evidence"]["witness"] is None,
            "Incorrect completion boundary",
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    cli = parser.parse_args().cli.resolve(strict=True)
    with TemporaryDirectory(prefix="delayed-votes-") as temp:
        traces = Path(temp) / "traces"
        raw = subprocess.check_output(
            [
                cli,
                "check",
                MODEL,
                "--all",
                "--json",
                "--solver",
                "exhaustive",
                "--work-limit",
                "5000000",
                "--trace-dir",
                traces,
            ],
            timeout=90,
        )
        batch = json.loads(raw)
        verify(batch, (cli, traces))
        completion_boundary(cli, batch)


if __name__ == "__main__":
    main()

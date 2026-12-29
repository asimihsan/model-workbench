"""Validate the scheduled Ben-Or graphs and strict witnesses against receive tables."""

import argparse
import hashlib
import json
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from check_one_round import atom, fields, require
from scheduled_oracle import (
    NODES,
    UNCERTAIN,
    VALUES,
    Setting,
    State,
    changes_decision,
    edges,
    explore,
    initial,
)

MODEL = Path(__file__).with_name("two_round_schedules.model")
SETTINGS = {
    "OriginalDecisionSchedule": Setting("DecisionPressure"),
    "OriginalEndorsementSchedule": Setting("EndorsementPressure"),
    "RelaxedDecision": Setting("DecisionPressure", decide=3),
    "RelaxedEndorsement": Setting("EndorsementPressure", endorse=3),
    "RepeatedDecision": Setting("Unanimous"),
    "BoundaryDecision": Setting("LastResponder"),
}
PROBES = {
    "SomeoneDecides": "someone_decides",
    "FirstRoundDecision": "first_round_decision",
    "MatchingRepeat": "matching_repeat",
}


def decode_state(items: list[dict[str, Any]]) -> State:
    data = fields(items)

    def votes(key: str) -> tuple[str, ...]:
        value = data[key]
        require(value["kind"] == "map" and len(value["value"]) == 6, f"Invalid {key} map")
        entries = {atom(node, "Replica"): atom(vote, "Vote") for node, vote in value["value"]}
        require(
            set(entries) == set(NODES + "F") and entries["F"] == UNCERTAIN, f"Invalid {key} slots"
        )
        return tuple(entries[node] for node in NODES)

    rounds = {"First": 1, "Second": 2}
    repeated = data["repeatedDecision"]
    require(
        repeated["kind"] == "bool" and type(repeated["value"]) is bool,
        "Invalid repeated-decision marker",
    )
    return State(
        rounds[atom(data["round"], "Round")],
        atom(data["phase"], "Phase"),
        atom(data["turn"], "Replica"),
        votes("estimate"),
        votes("endorsement"),
        votes("decision"),
        repeated["value"] is True,
    )


def verify_trace(
    trace: dict[str, Any], scenario: str, property_name: str, source_sha256: str
) -> int:
    payload = trace["payload"]
    setting = SETTINGS[scenario]
    require(
        payload["model"] == "BenOrTwoRounds"
        and payload["scenario"] == scenario
        and payload["property"] == property_name
        and payload["source_sha256"] == source_sha256,
        "Trace identity changed",
    )
    bindings = fields(payload["bindings"])
    require(atom(bindings["schedule"], "Schedule") == setting.schedule, "Trace schedule changed")
    for name, expected in (
        ("strictEndorse", setting.endorse == 4),
        ("strictDecide", setting.decide == 4),
    ):
        require(
            bindings[name]["kind"] == "bool" and bindings[name]["value"] is expected,
            f"Trace threshold changed: {name}",
        )
    witness = payload["witness"]
    previous = decode_state(witness["initial"])
    current = previous
    require(previous == initial(setting), "Wrong initial estimates")
    require(bool(witness["steps"]), "The scheduled case must exercise at least one action")
    for index, step in enumerate(witness["steps"], start=1):
        action = step["action"]
        arguments = fields(step["arguments"])
        node = atom(arguments["p"], "Replica")
        call = (
            (action, node, atom(arguments["value"], "Vote"))
            if action == "respond"
            else (action, node)
        )
        previous, current = current, decode_state(step["destination"])
        require(
            edges(setting, previous).get(call) == current,
            f"Impossible scheduled call {index}: {call}",
        )

    evidence = {
        "Agreement": set(VALUES).issubset(current.decision),
        "Finality": changes_decision(previous, current),
        "SomeoneDecides": any(vote != UNCERTAIN for vote in current.decision),
        "FirstRoundDecision": previous.round == 1
        and any(vote != UNCERTAIN for vote in current.decision),
        "MatchingRepeat": current.repeated and not previous.repeated,
    }
    require(evidence[property_name], f"Trace does not demonstrate {property_name}")
    if scenario == "RelaxedDecision" and property_name == "Finality":
        for index, replica, value in ((11, "A", "Zero"), (26, "B", "One"), (27, "A", "One")):
            step = witness["steps"][index - 1]
            arguments = fields(step["arguments"])
            require(
                step["action"] == "respond"
                and atom(arguments["p"], "Replica") == replica
                and atom(arguments["value"], "Vote") == value
                and decode_state(step["destination"]).decision[NODES.index(replica)] == value,
                f"Tutorial sequence changed at call {index}",
            )
    if scenario == "BoundaryDecision":
        require(
            previous.round == 1 and current.round == 2 and current.decision[-1] == "Zero",
            "The boundary witness must first decide as the final replica advances the round",
        )
    return len(witness["steps"])


def oracle_inventory() -> dict[tuple[str, str], tuple[str, int, int]]:
    inventory = {}
    for scenario, setting in SETTINGS.items():
        graph = explore(setting)
        print(
            scenario,
            "next-round estimates",
            graph.next_estimates,
            "final states",
            graph.completions,
        )
        properties = ["Finality"]
        if scenario == "BoundaryDecision":
            properties = ["FirstRoundDecision"]
        elif scenario == "RepeatedDecision":
            properties += ["FirstRoundDecision", "MatchingRepeat"]
        else:
            properties += ["Agreement"]
            if scenario.startswith("Original"):
                properties += ["SomeoneDecides", "FirstRoundDecision"]
            else:
                properties += ["ScheduleIntegrity"]
        for name in properties:
            if name in PROBES:
                verdict = "found" if getattr(graph, PROBES[name]) else "unreachable"
            else:
                passed = {
                    "Agreement": graph.agreement,
                    "Finality": graph.finality,
                    "ScheduleIntegrity": graph.schedule_integrity,
                }[name]
                verdict = "holds" if passed else "violation"
            inventory[scenario, name] = verdict, graph.states, graph.named_edges
    return inventory


def qualify(cli: Path, directory: Path) -> None:
    traces = directory / "traces"
    run = subprocess.run(
        [
            str(cli),
            "check",
            str(MODEL),
            "--all",
            "--json",
            "--trace-dir",
            str(traces),
            "--solver",
            "exhaustive",
            "--work-limit",
            "5000000",
        ],
        capture_output=True,
        check=False,
        timeout=90,
    )
    require(run.returncode == 0, f"Two-round checks failed: {run.stderr.decode(errors='replace')}")
    report = json.loads(run.stdout)
    digest = hashlib.sha256(MODEL.read_bytes()).hexdigest()
    require(
        report["schema"] == "model-workbench/check-all/v2" and report["source_sha256"] == digest,
        "Wrong two-round batch identity",
    )
    inventory = oracle_inventory()
    require(len(report["rows"]) == len(inventory), "Wrong two-round query inventory")
    for row in report["rows"]:
        query = row["query"]
        scenario, property_name = query["scenario"], query["property"]
        expected, states, named_edges = inventory.pop((scenario, property_name))
        result = row["result"]
        selection = result["selection"]
        require(
            selection["scenario"] == scenario
            and selection["property"] == property_name
            and result["source_sha256"] == digest
            and result["verdict"] == expected
            and result["judgement"] == "met",
            f"Unexpected two-round result for {scenario}/{property_name}: {result}",
        )
        if expected in ("holds", "unreachable"):
            stats = result["evidence"]["stats"]
            require(
                stats["states"] == str(states) and stats["named_edges"] == str(named_edges),
                f"Oracle graph differs for {scenario}/{property_name}",
            )
        else:
            path = traces / f"{scenario}-{property_name}.trace.json"
            trace = path.read_bytes()
            require(
                row["trace"]["status"] == "saved"
                and row["trace"]["sha256"] == hashlib.sha256(trace).hexdigest(),
                f"Wrong two-round trace receipt for {scenario}/{property_name}",
            )
            calls = verify_trace(json.loads(trace), scenario, property_name, digest)
            if (scenario, property_name) in {
                ("OriginalDecisionSchedule", "SomeoneDecides"),
                ("RelaxedDecision", "Agreement"),
            }:
                require(calls == 26, "Decision schedule no longer matches the external bound")
            subprocess.run([str(cli), "replay", str(MODEL), str(path)], check=True, timeout=30)
            print(scenario, property_name, expected, calls)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    cli = parser.parse_args().cli.resolve(strict=True)
    with TemporaryDirectory(prefix="workbench-ben-or-two-rounds-") as scratch:
        qualify(cli, Path(scratch))


if __name__ == "__main__":
    main()

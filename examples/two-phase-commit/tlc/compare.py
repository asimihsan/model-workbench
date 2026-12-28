"""Compare native Workbench Two-Phase Commit with TLC and a Python oracle."""

import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path
from typing import Literal, TypedDict

from oracle import Action, Edge, State, verified_graph, verify_target


class Atom(TypedDict):
    kind: Literal["atom"]
    value: dict[str, str]


class Bool(TypedDict):
    kind: Literal["bool"]
    value: bool


class AtomSet(TypedDict):
    kind: Literal["set"]
    value: list[Atom]


class AtomMap(TypedDict):
    kind: Literal["map"]
    value: list[tuple[Atom, Atom]]


class Binding(TypedDict):
    name: str
    value: Atom | Bool | AtomSet | AtomMap


class Step(TypedDict):
    action: str
    arguments: list[Binding]
    destination: list[Binding]


class Witness(TypedDict):
    initial: list[Binding]
    steps: list[Step]


def atom_name(atom: Atom, sort: str) -> str:
    if atom["kind"] != "atom" or atom["value"]["sort"] != sort:
        raise ValueError(f"Expected a Workbench atom of sort {sort}")
    return atom["value"]["name"]


def participant(atom: Atom) -> int:
    name = atom_name(atom, "RM")
    match = re.fullmatch(r"@RM#(0|[1-9][0-9]*)", name)
    if match is None:
        raise ValueError(f"Unexpected Workbench participant: {name}")
    return int(match[1])


def decode(bindings: list[Binding], count: int) -> State:
    values = {binding["name"]: binding["value"] for binding in bindings}
    statuses, manager = values["state"], values["tm"]
    sent, received = values["preparedMessages"], values["receivedPrepared"]
    commit, abort = values["commitMessage"], values["abortMessage"]
    if (
        statuses["kind"] != "map"
        or manager["kind"] != "atom"
        or sent["kind"] != "set"
        or received["kind"] != "set"
        or commit["kind"] != "bool"
        or abort["kind"] != "bool"
    ):
        raise ValueError("Unexpected Workbench state value types")
    rows = sorted(
        (participant(role), atom_name(phase, "RMState").lower())
        for role, phase in statuses["value"]
    )
    if [index for index, _ in rows] != list(range(count)):
        raise ValueError("Unexpected participant identities in native witness")
    managers = {"Init": "init", "TMCommitted": "committed", "TMAborted": "aborted"}
    return State(
        tuple(phase for _, phase in rows),
        managers[atom_name(manager, "TMState")],
        frozenset(map(participant, sent["value"])),
        frozenset(map(participant, received["value"])),
        commit["value"],
        abort["value"],
    )


def run_cli(cli: Path, expected: int, *args: str | Path) -> str:
    result = subprocess.run([cli, *args], check=False, capture_output=True, text=True, timeout=30)
    if result.returncode != expected:
        raise ValueError(
            f"Workbench {args[0]} returned {result.returncode}, expected {expected}: "
            f"{result.stderr}\n{result.stdout}"
        )
    return result.stdout


def check(
    cli: Path,
    revision: str,
    model: Path,
    scenario: str,
    prop: str,
    verdict: str,
    trace: Path | None = None,
) -> tuple[int, int]:
    trace_args = ("--trace", trace) if trace is not None else ()
    output = run_cli(
        cli,
        int(verdict == "violation"),
        "check",
        model,
        "--scenario",
        scenario,
        "--property",
        prop,
        "--json-v1",
        *trace_args,
    )
    label = f"{model.stem}-{scenario}-{prop}"
    model.with_name(f"{label}.check.json").write_text(output)
    doc = json.loads(output)
    report = doc["result"]
    selected = report["selection"]
    if (
        doc["schema"] != "model-workbench/check/v1"
        or doc["engine"]["revision"] != revision
        or doc["source_sha256"] != hashlib.sha256(model.read_bytes()).hexdigest()
        or doc["diagnostic"] is not None
        or (selected["model"], selected["scenario"], selected["property"])
        != ("TwoPhaseCommit", scenario, prop)
        or report["verdict"] != verdict
        or report["coverage"] != "labeled"
    ):
        raise ValueError(f"Unexpected Workbench result, evidence identity or coverage for {label}")
    if trace is not None:
        identity = doc["evidence"]["trace"]
        if (
            identity["status"] != "saved"
            or identity["sha256"] != hashlib.sha256(trace.read_bytes()).hexdigest()
        ):
            raise ValueError(f"Trace digest mismatch for {label}")
        replay = run_cli(cli, 0, "replay", model, trace)
        trace.with_suffix(".replay.txt").write_text(replay)
    return int(report["stats"]["states"]), int(report["stats"]["named_edges"])


def verify_witness(path: Path, count: int, broken: bool, edges: set[Edge], distance: int) -> None:
    witness: Witness = json.loads(path.read_text())["payload"]["witness"]
    state = decode(witness["initial"], count)
    if state != State(("working",) * count) or len(witness["steps"]) != distance:
        raise ValueError(
            f"Native witness initial state or shortest distance differs for {path.stem}"
        )
    for step in witness["steps"]:
        args = step["arguments"]
        member = None
        if args:
            if len(args) != 1:
                raise ValueError("Unexpected number of Workbench action bindings")
            arg = args[0]["value"]
            if arg["kind"] != "atom":
                raise ValueError("Expected a resource manager in the Workbench action")
            member = participant(arg)
        action = Action(step["action"], member)
        target = decode(step["destination"], count)
        if (state, action, target) not in edges:
            raise ValueError(f"Native witness transition is absent in the oracle: {action}")
        state = target
    verify_target(state, broken)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("workbench", type=Path)
    parser.add_argument("revision")
    args = parser.parse_args()
    output = args.output.resolve(strict=True)
    cli = args.workbench.resolve(strict=True)
    source = Path(__file__).resolve().parent.parent.joinpath("two_phase_commit.model").read_text()
    scope = "scope RM = exactly 2"
    if source.count(scope) != 2:
        raise ValueError("Expected two explicit resource manager scopes in the model")
    for count in (2, 3, 4):
        model = output / f"two-phase-{count}.model"
        model.write_text(source.replace(scope, f"scope RM = exactly {count}"))
        for scenario, broken in (("Safe", False), ("Broken", True)):
            states, edges, distance = verified_graph(output, count, broken)
            measured = check(cli, args.revision, model, scenario, "Defined", "holds")
            if measured != (states, len(edges)):
                raise ValueError(
                    f"Native Workbench graph counts disagree for {scenario}, scope {count}"
                )
            trace = output / f"{scenario}-{count}.trace.json"
            if broken:
                check(cli, args.revision, model, scenario, "Consistent", "violation", trace)
            else:
                check(cli, args.revision, model, scenario, "Consistent", "holds")
                check(cli, args.revision, model, scenario, "AllCommitted", "found", trace)
            verify_witness(trace, count, broken, edges, distance)
            print(
                f"{count} {scenario}: {states} states, {len(edges)} named edges, witness length {distance}"
            )


if __name__ == "__main__":
    main()

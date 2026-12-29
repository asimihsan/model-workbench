"""Compare native CLI checks and saved traces with the concrete receive oracle."""

import argparse
import hashlib
import json
import subprocess
from dataclasses import dataclass
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from receive_oracle import (
    NODES,
    Message,
    Policy,
    State,
    check_receive_boundaries,
    explore,
    initial,
    successors,
)

MODEL = Path(__file__).with_name("one_round.model")
ONE_FAULT = frozenset("F")
TWO_FAULTS = frozenset("EF")
FIXED_ONES = frozenset("AB")
ATOMS = {
    "Silent": None,
    "Proposed": "proposed",
    "Uncertain": Message.UNCERTAIN,
    "EndorsedZero": Message.ZERO,
    "EndorsedOne": Message.ONE,
    "Pending": None,
    "Zero": Message.ZERO,
    "One": Message.ONE,
}


@dataclass(frozen=True)
class Case:
    scenario: str
    policy: Policy
    property: str
    verdict: str


FIXED_CASES = (
    Case("Default", Policy(ONE_FAULT), "Agreement", "holds"),
    Case("EarlyEndorse", Policy(ONE_FAULT, endorse=3), "Agreement", "holds"),
    Case("EarlyDecide", Policy(ONE_FAULT, decide=3), "Agreement", "holds"),
    Case("EarlyBoth", Policy(ONE_FAULT, 3, 3), "Agreement", "violation"),
    Case("TwoFaults", Policy(TWO_FAULTS), "Agreement", "violation"),
    Case("NoDecisions", Policy(ONE_FAULT, decisions_enabled=False), "Agreement", "holds"),
    Case("Default", Policy(ONE_FAULT), "SomeoneDecides", "found"),
    Case("Default", Policy(ONE_FAULT), "EveryoneDecides", "found"),
    Case(
        "NoDecisions", Policy(ONE_FAULT, decisions_enabled=False), "SomeoneDecides", "unreachable"
    ),
    Case(
        "NoDecisions", Policy(ONE_FAULT, decisions_enabled=False), "EveryoneDecides", "unreachable"
    ),
)
FULL_CASES = (
    Case("AllInputs", Policy(ONE_FAULT), "Agreement", "holds"),
    Case("AllEarlyEndorse", Policy(ONE_FAULT, endorse=3), "Agreement", "holds"),
    Case("AllEarlyDecide", Policy(ONE_FAULT, decide=3), "Agreement", "holds"),
    Case("AllEarlyBoth", Policy(ONE_FAULT, 3, 3), "Agreement", "violation"),
    Case("AllTwoFaults", Policy(TWO_FAULTS), "Agreement", "violation"),
    Case("AllInputs", Policy(ONE_FAULT), "UnanimousValidity", "holds"),
)


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def atom(data: dict[str, Any], sort: str) -> str:
    require(data["kind"] == "atom" and data["value"]["sort"] == sort, f"Invalid {sort} atom")
    name = data["value"]["name"]
    if not isinstance(name, str):
        msg = f"Invalid {sort} atom name"
        raise TypeError(msg)
    return name


def fields(items: list[dict[str, Any]]) -> dict[str, Any]:
    values = {field["name"]: field["value"] for field in items}
    require(len(values) == len(items), "Duplicate field in trace")
    return values


def map_values(data: dict[str, Any], sort: str) -> tuple[Message | str | None, ...]:
    require(data["kind"] == "map", "Invalid replica map")
    values = {atom(node, "Replica"): ATOMS[atom(value, sort)] for node, value in data["value"]}
    require(set(values) == set(NODES) and len(data["value"]) == len(NODES), "Invalid replica keys")
    return tuple(values[node] for node in NODES)


def state(items: list[dict[str, Any]]) -> State:
    values = fields(items)
    require(set(values) == {"sent", "decision"}, "Unexpected state fields")
    phases = map_values(values["sent"], "Response")
    decisions = map_values(values["decision"], "Choice")
    require(all(value is None or isinstance(value, Message) for value in decisions), "Bad decision")
    return phases, tuple(value if isinstance(value, Message) else None for value in decisions)


def replica_set(data: dict[str, Any]) -> frozenset[str]:
    require(data["kind"] == "set", "Invalid replica set")
    members = frozenset(atom(item, "Replica") for item in data["value"])
    require(len(members) == len(data["value"]), "Duplicate replica set member")
    return members


def validate_bindings(
    bindings: dict[str, Any], case: Case, *, scenario_only: bool = False
) -> frozenset[str]:
    expected_names = {"faulty", "strictEndorse", "strictDecide", "decisionsEnabled"}
    omit_ones = scenario_only and case.scenario.startswith("All")
    if not omit_ones:
        expected_names.add("ones")
    require(set(bindings) == expected_names, "Unexpected binding inventory")
    faults = replica_set(bindings["faulty"])
    ones: frozenset[str] = frozenset() if omit_ones else replica_set(bindings["ones"])
    require(
        faults == case.policy.faulty and ones <= set(NODES) - faults, "Invalid replica bindings"
    )
    require(case.scenario.startswith("All") or ones == FIXED_ONES, "Fixed inputs changed")
    for name, expected in (
        ("strictEndorse", case.policy.endorse == 4),
        ("strictDecide", case.policy.decide == 4),
        ("decisionsEnabled", case.policy.decisions_enabled),
    ):
        binding = bindings[name]
        require(
            binding["kind"] == "bool" and binding["value"] is expected, f"Invalid {name} binding"
        )

    return ones


def validate_trace(trace: dict[str, Any], case: Case, source_digest: str) -> None:
    payload = trace["payload"]
    require(payload["source_sha256"] == source_digest, "Trace source changed")
    require(payload["scenario"] == case.scenario, "Trace scenario changed")
    require(payload["property"] == case.property, "Trace property changed")
    ones = validate_bindings(fields(payload["bindings"]), case)

    witness = payload["witness"]
    previous = state(witness["initial"])
    require(previous == initial(), "Invalid initial state")
    for index, step in enumerate(witness["steps"], start=1):
        arguments = fields(step["arguments"])
        require(set(arguments) == {"p"}, f"Unexpected step {index} arguments")
        command = step["action"], atom(arguments["p"], "Replica")
        destination = state(step["destination"])
        expected = successors(previous, case.policy, ones).get(command)
        require(destination == expected, f"Impossible step {index}: {command}")
        previous = destination

    decisions = previous[1]
    if case.property == "Agreement":
        established = {Message.ZERO, Message.ONE}.issubset(decisions)
    elif case.property == "SomeoneDecides":
        established = any(decision is not None for decision in decisions)
    elif case.property == "EveryoneDecides":
        established = all(
            node in case.policy.faulty or decision is not None
            for node, decision in zip(NODES, decisions, strict=True)
        )
    else:
        msg = f"Unexpected witness property {case.property}"
        raise ValueError(msg)
    require(established, "Trace does not establish its reported result")


def run_check(
    cli: Path,
    case: Case,
    limit: int,
    trace_path: Path | None = None,
    *,
    model: Path = MODEL,
) -> tuple[int, dict[str, Any]]:
    command = [
        str(cli),
        "check",
        str(model),
        "--scenario",
        case.scenario,
        "--property",
        case.property,
        "--solver",
        "exhaustive",
        "--work-limit",
        str(limit),
        "--json",
    ]
    if trace_path is not None:
        command += ["--trace", str(trace_path)]
    run = subprocess.run(command, capture_output=True, check=False, timeout=180)
    require(bool(run.stdout), f"Check produced no JSON: {run.stderr.decode(errors='replace')}")
    decoded = json.loads(run.stdout)
    require(decoded["schema"] == "model-workbench/check/v2", "Unexpected check report schema")
    request = decoded["request"]
    require(request["scenario"] == case.scenario, "Request scenario changed")
    require(request["property"] == case.property, "Request property changed")
    require(request["work_limit"] == str(limit), "Request work limit changed")
    require(request["solver"] == "exhaustive", "Request solver changed")
    return run.returncode, decoded


def checked_result(report: dict[str, Any], case: Case, limit: int) -> dict[str, Any]:
    require(report["status"] == "checked", f"Check failed: {case}: {report}")
    result = report["result"]
    require(
        result["source_sha256"] == hashlib.sha256(MODEL.read_bytes()).hexdigest(),
        "Result source changed",
    )
    require(result["work_limit"] == str(limit), "Result work limit changed")
    selection = result["selection"]
    require(selection["model"] == "BenOrOneRound", "Result model changed")
    require(selection["scenario"] == case.scenario, "Result scenario changed")
    require(selection["property"] == case.property, "Result property changed")
    validate_bindings(fields(selection["bindings"]), case, scenario_only=True)
    return result


def check_case(cli: Path, case: Case, full: bool, directory: Path) -> int:
    digest = hashlib.sha256(MODEL.read_bytes()).hexdigest()
    trace_path = directory / f"{case.scenario}-{case.property}.json"
    limit = 10**9 if full else 25_000_000
    code, report = run_check(cli, case, limit, trace_path)
    require(code == 0, f"Check exited {code}: {case}: {report}")
    result = checked_result(report, case, limit)
    require(result["verdict"] == case.verdict, f"Unexpected verdict: {case}: {result['verdict']}")
    require(result["judgement"] == "met", f"Declared expectation changed: {case}")
    stats = result["evidence"]["stats"]
    if case.verdict in ("holds", "unreachable"):
        free = sorted(set(NODES) - case.policy.faulty)
        assignments = (
            [
                frozenset(node for index, node in enumerate(free) if mask & (1 << index))
                for mask in range(1 << len(free))
            ]
            if full
            else [FIXED_ONES]
        )
        graphs = [explore(case.policy, ones) for ones in assignments]
        for graph in graphs:
            refutes = {
                "Agreement": graph.disagreements,
                "UnanimousValidity": graph.invalid,
                "SomeoneDecides": graph.someone,
                "EveryoneDecides": graph.everyone,
            }
            require(not refutes[case.property], f"Oracle disagrees with the verdict: {case}")
        require(int(stats["admissible_instances"]) == len(graphs), f"Wrong input inventory: {case}")
        require(
            int(stats["states"]) == sum(graph.states for graph in graphs), f"Wrong states: {case}"
        )
        require(
            int(stats["named_edges"]) == sum(graph.edges for graph in graphs),
            f"Wrong edges: {case}",
        )
        require(not trace_path.exists(), f"Unexpected trace: {case}")
    else:
        require(report["trace"]["status"] == "saved", f"Missing trace: {case}")
        require(
            report["trace"]["sha256"] == hashlib.sha256(trace_path.read_bytes()).hexdigest(),
            f"Wrong trace publication digest: {case}",
        )
        validate_trace(json.loads(trace_path.read_bytes()), case, digest)
        subprocess.run([str(cli), "replay", str(MODEL), str(trace_path)], check=True, timeout=30)
    print(case.scenario, case.property, case.verdict, stats["work"])
    return int(stats["work"])


def check_faulty_input(cli: Path, directory: Path) -> None:
    path = directory / "faulty-input.model"
    source = MODEL.read_text()
    invalid = source.replace("bind ones = {A, B}", "bind ones = {A, F}")
    require(invalid != source, "Faulty-input mutation did not bind a Byzantine sender")
    path.write_text(invalid)
    code, report = run_check(cli, FIXED_CASES[0], 25_000_000, model=path)
    require(
        code == 2 and report["result"]["verdict"] == "no_admissible_configuration",
        f"Faulty input was not rejected: {report}",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument(
        "--full", action="store_true", help="also verify exhaustive input scenarios"
    )
    options = parser.parse_args()
    cli = options.cli.resolve(strict=True)
    check_receive_boundaries()
    with TemporaryDirectory(prefix="workbench-ben-or-") as scratch:
        directory = Path(scratch)
        check_faulty_input(cli, directory)
        for case in (*FIXED_CASES, *(FULL_CASES if options.full else ())):
            work = check_case(cli, case, case in FULL_CASES, directory)
            if case in (FIXED_CASES[0], FIXED_CASES[3]):
                code, report = run_check(cli, case, work)
                result = checked_result(report, case, work)
                require(
                    code == 0
                    and result["verdict"] == case.verdict
                    and result["judgement"] == "met",
                    f"Exact allowance failed: {case}",
                )
                code, report = run_check(cli, case, work - 1)
                result = checked_result(report, case, work - 1)
                require(
                    code == 3
                    and result["verdict"] == "cutoff"
                    and result["judgement"] == "unresolved",
                    f"One-below allowance gave a definitive result: {case}",
                )


if __name__ == "__main__":
    main()

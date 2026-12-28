"""Check typed finite lowering with independent routing and pinned Z3 oracles."""

import argparse
import hashlib
import itertools
import json
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Callable, Collection, Mapping, Sequence
from dataclasses import dataclass
from importlib import import_module
from pathlib import Path

from access_table_controls import controls as check_access_tables
from alloy_evidence import verify_alloy_run
from routing_policy_controls import controls as check_worker_routing
from symbolic_map_controls import controls as check_symbolic_maps

z3 = import_module("z3")

Z3_VERSION = "4.15.4"
ALLOY_VERSION = "6.2.0"
PAIRS = tuple((request, worker) for request in range(2) for worker in range(2))
type Routes = set[tuple[int, int]]
type JoinFilter = Callable[[set[int], set[int]], bool]


@dataclass(frozen=True)
class RoutingVerdicts:
    name: str
    expression: str
    admissible: bool
    matching: bool
    violating: bool


def invoke(
    probe: Path,
    path: Path,
    mode: str,
    witness: str | None = None,
    options: Sequence[str] = (),
    *,
    scenario: str = "S",
    property_name: str = "AllRouted",
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [probe, path, scenario, property_name, mode, *options],
        input=witness,
        capture_output=True,
        text=True,
        timeout=10,
        check=False,
    )


def solve_dimacs(dimacs: str, expected_count: int | None = None) -> tuple[str, list[bool] | None]:
    header, *lines = dimacs.splitlines()
    marker, format_, variables, count = header.split()
    if (marker, format_) != ("p", "cnf") or len(lines) != int(count):
        raise ValueError("Invalid DIMACS header or clause count")
    atoms = [z3.Bool(f"x{index}") for index in range(int(variables))]
    solver = z3.Solver()
    solver.set(timeout=5_000)
    for line in lines:
        *literals, ending = map(int, line.split())
        if ending != 0 or any(not 1 <= abs(value) <= len(atoms) for value in literals):
            raise ValueError("Invalid DIMACS literal or line terminator")
        solver.add(
            z3.Or(
                *(
                    atoms[value - 1] if value > 0 else z3.Not(atoms[-value - 1])
                    for value in literals
                )
            )
        )
    result = solver.check()
    assignment = None
    count = 0
    conclusion = str(result)
    while result == z3.sat:
        model = solver.model()
        bits = [bool(z3.is_true(model.eval(atom, model_completion=True))) for atom in atoms]
        if assignment is None:
            assignment = bits
        if expected_count is None:
            break
        count += 1
        if count > expected_count:
            raise ValueError(f"More than {expected_count} DIMACS assignments")
        solver.add(
            z3.Or(*(z3.Not(atom) if bit else atom for atom, bit in zip(atoms, bits, strict=True)))
        )
        result = solver.check()
    if expected_count is not None and (result != z3.unsat or count != expected_count):
        raise ValueError(f"Expected {expected_count} DIMACS assignments, got {count} then {result}")
    return conclusion, assignment


def check(
    probe: Path,
    path: Path,
    fact: str,
    allowed: Callable[[Routes], bool],
    *,
    universal: bool = False,
) -> tuple[bool, bool]:
    property_kind = "invariant" if universal else "predicate"
    query = "check AllRouted in S" if universal else "find instance AllRouted in S"
    path.write_text(
        "model Routing {\n"
        "  sig Request sig Worker const routes: Rel<Request,Worker>\n"
        f"  fact Allowed = {fact}\n"
        f"  {property_kind} AllRouted = all r in Request: any w in Worker: (r,w) in routes\n"
        "  scenario S { scope Request = exactly 2 scope Worker = exactly 2 }\n"
        f"  {query}\n"
        "}\n",
        encoding="ascii",
    )
    possible = [
        {pair for pair, present in zip(PAIRS, bits, strict=True) if present}
        for bits in itertools.product((False, True), repeat=len(PAIRS))
    ]
    admissible = [routes for routes in possible if allowed(routes)]
    matching = [
        routes
        for routes in admissible
        if all(any((request, worker) in routes for worker in range(2)) for request in range(2))
        != universal
    ]
    return check_model(probe, path, admissible, matching, universal=universal)


def check_model(
    probe: Path,
    path: Path,
    admissible: Collection[object],
    matching: Collection[object],
    *,
    universal: bool = False,
    exact_counts: bool = False,
    scenario: str = "S",
    property_name: str = "AllRouted",
) -> tuple[bool, bool]:
    def invoke_case(
        mode: str, witness: str | None = None, options: Sequence[str] = ()
    ) -> subprocess.CompletedProcess[str]:
        return invoke(
            probe, path, mode, witness, options, scenario=scenario, property_name=property_name
        )

    for mode, instances in (("facts", admissible), ("target", matching)):
        exported = invoke_case(mode)
        if exported.returncode:
            raise ValueError(f"{mode} export failed: {exported.stderr}")
        result, witness = solve_dimacs(exported.stdout, len(instances) if exact_counts else None)
        if result != ("sat" if instances else "unsat"):
            raise ValueError(
                f"Z3 disagreed with structural controls in {path.name}, {mode}: {result}"
            )
        if mode == "target" and witness is not None:
            verified = invoke_case("verify", json.dumps(witness))
            if verified.returncode:
                raise ValueError(f"Typed witness verification failed: {verified.stderr}")
            witness[0] = False
            tampered = invoke_case("verify", json.dumps(witness))
            oversized = invoke_case("verify", " " * (128 * 1024 + 1))
            if (
                "assignment does not satisfy" not in tampered.stderr
                or not tampered.returncode
                or "assignment exceeds its byte limit" not in oversized.stderr
                or not oversized.returncode
            ):
                raise ValueError("Typed witness probe accepted a tampered or oversized assignment")

    matched, absent = ("violation", "holds") if universal else ("match", "no_match")
    expected = matched if matching else absent if admissible else "no_admissible_configuration"
    witnesses = {}
    for solver_mode in ("scan", "indexed", "minimized-scan", "minimized-indexed"):
        # Keep the original command in the compatibility checks.
        options = ("1000000",) if solver_mode == "scan" else ("1000000", solver_mode)
        owned = invoke_case("owned", options=options)
        if owned.returncode:
            raise ValueError(f"Owned check failed in {solver_mode}: {owned.stderr}")
        result = json.loads(owned.stdout)
        if (
            result["schema"] != "model-workbench/structural-solver-probe/v2"
            or result["source_sha256"] != hashlib.sha256(path.read_bytes()).hexdigest()
            or result["scenario"] != scenario
            or result["search_work"] != "1000000"
            or result["property"] != property_name
            or result["solver_mode"] != solver_mode
            or result["verdict"] != expected
            or (result["assignment"] is None) != (not matching)
        ):
            raise ValueError(
                f"Owned check disagreed with structural controls in {path.name}: {result}"
            )
        assignment = result["assignment"]
        if matching and invoke_case("verify", json.dumps(assignment)).returncode:
            raise ValueError(f"The owned solution from {solver_mode} did not verify")
        witnesses[solver_mode] = assignment
    if (
        witnesses["scan"] != witnesses["indexed"]
        or witnesses["minimized-scan"] != witnesses["minimized-indexed"]
    ):
        raise ValueError("Indexed selection changed a completed search witness")
    return bool(admissible), bool(matching)


def check_alloy(directory: Path, cases: Sequence[RoutingVerdicts]) -> None:
    definitions = [
        "sig Request {}",
        "sig Worker {}",
        "one sig Network { routes: Request -> Worker }",
        "pred allRouted { all r: Request | some r.(Network.routes) }",
    ]
    expected = {}
    for case in cases:
        for suffix, predicate, satisfiable in (
            ("Facts", case.expression, case.admissible),
            ("Target", f"({case.expression}) and allRouted", case.matching),
        ):
            label = case.name + suffix
            definitions.append(
                f"{label}: run {{ {predicate} }} for exactly 2 Request, exactly 2 Worker"
            )
            expected[label] = satisfiable
        label = case.name + "Claim"
        definitions.append(f"assert {label} {{ ({case.expression}) implies allRouted }}")
        definitions.append(f"check {label} for exactly 2 Request, exactly 2 Worker")
        expected[label] = case.violating
    run_alloy(directory, "routing", definitions, expected)


def run_alloy(
    directory: Path, name: str, definitions: Sequence[str], expected: Mapping[str, bool]
) -> None:
    jar = shutil.which("alloy.jar")
    if jar is None:
        raise ValueError("The pinned Alloy JAR is required")
    command = ["java", "-jar", jar]
    version = subprocess.check_output([*command, "version"], text=True, timeout=30).strip()
    if version != ALLOY_VERSION:
        raise ValueError(f"Expected Alloy {ALLOY_VERSION}, got {version}")
    source = directory / f"{name}.als"
    source.write_text("\n".join(definitions) + "\n", encoding="ascii")
    output = directory / f"alloy-{name}"
    run = subprocess.run(
        [*command, "exec", "-s", "sat4j", "-c", "*", "-t", "json", "-o", output, source],
        check=False,
        stderr=subprocess.PIPE,
        text=True,
        timeout=60,
    )
    sys.stderr.write(run.stderr)
    run.check_returncode()
    receipt = json.loads((output / "receipt.json").read_text(encoding="utf-8"))
    verify_alloy_run(receipt, run.stderr, expected)


def join_case_definitions() -> list[tuple[str, str, str, JoinFilter]]:
    return [
        ("Any", "some Caller", "true", lambda l, r: True),
        (
            "Empty",
            "no Network.left",
            "all c in Caller: all h in Hub: not ((c,h) in left)",
            lambda l, r: not l,
        ),
        (
            "Full",
            "Network.left = Caller -> Hub and Network.right = Hub -> Receiver",
            "(all c in Caller: all h in Hub: (c,h) in left) and (all h in Hub: all r in Receiver: (h,r) in right)",
            lambda l, r: l == r == {0, 1},
        ),
        ("Impossible", "no Caller", "false", lambda l, r: False),
    ]


def check_join(probe: Path | None, directory: Path, *, alloy: bool) -> None:
    definitions = [
        "sig Caller {}",
        "abstract sig Hub {}",
        "one sig HubA, HubB extends Hub {}",
        "sig Receiver {}",
        "one sig Network { left: Caller -> Hub, right: Hub -> Receiver }",
    ]
    expected = {}
    hub_sets = [{i for i in range(2) if mask & (1 << i)} for mask in range(4)]
    for name, expression, fact, allowed in join_case_definitions():
        path = directory / f"join-{name}.model"
        path.write_text(
            "model Routing {\n"
            "  sig Caller sig Hub sig Receiver\n"
            "  const left: Rel<Caller,Hub> const right: Rel<Hub,Receiver>\n"
            f"  fact Allowed = {fact}\n"
            "  predicate AllRouted = left.right != {}\n"
            "  scenario S { scope Caller = exactly 1 scope Hub = exactly 2 scope Receiver = exactly 1 }\n"
            "  find instance AllRouted in S\n"
            "}\n",
            encoding="ascii",
        )
        admissible = [(l, r) for l, r in itertools.product(hub_sets, repeat=2) if allowed(l, r)]
        matching = [(l, r) for l, r in admissible if l & r]
        if probe is not None:
            check_model(probe, path, admissible, matching, exact_counts=True)
        for suffix, predicate, instances in (
            ("Facts", expression, admissible),
            ("Target", f"({expression}) and some (Network.left).(Network.right)", matching),
        ):
            label = name + suffix
            definitions.append(
                f"{label}: run {{ {predicate} }} for exactly 1 Caller, exactly 2 Hub, exactly 1 Receiver"
            )
            expected[label] = bool(instances)
    if alloy:
        # Pin each labeled input pair before asking Alloy to solve. This
        # avoids solution enumeration identifying swapped hub labels.
        for index, (left, right) in enumerate(itertools.product(hub_sets, repeat=2)):
            left_hubs = " + ".join("HubA" if h == 0 else "HubB" for h in sorted(left))
            right_hubs = " + ".join("HubA" if h == 0 else "HubB" for h in sorted(right))
            left_pin = f"Network.left = Caller -> ({left_hubs})" if left else "no Network.left"
            right_pin = (
                f"Network.right = ({right_hubs}) -> Receiver" if right else "no Network.right"
            )
            pins = f"{left_pin} and {right_pin}"
            for suffix, predicate, matches in (
                ("Facts", pins, True),
                ("Target", f"{pins} and some (Network.left).(Network.right)", bool(left & right)),
            ):
                label = f"Pin{index}{suffix}"
                definitions.append(
                    f"{label}: run {{ {predicate} }} for exactly 1 Caller, exactly 2 Hub, exactly 1 Receiver"
                )
                expected[label] = matches
        run_alloy(directory, "joins", definitions, expected)


def main(probe: Path, alloy: bool = False) -> None:
    if z3.get_version_string() != Z3_VERSION:
        raise ValueError(f"Expected pinned Z3 {Z3_VERSION}, got {z3.get_version_string()}")
    with tempfile.TemporaryDirectory() as directory:
        directory = Path(directory)
        path = directory / "routing.model"
        cases: list[tuple[str, str, str, Callable[[Routes], bool]]] = [
            ("Any", "some Request", "true", lambda routes: True),
            (
                "Empty",
                "no Network.routes",
                "all r in Request: all w in Worker: not ((r,w) in routes)",
                lambda routes: not routes,
            ),
            (
                "Routed",
                "allRouted",
                "all r in Request: any w in Worker: (r,w) in routes",
                lambda routes: all(any((r, w) in routes for w in range(2)) for r in range(2)),
            ),
            ("Impossible", "no Request", "false", lambda routes: False),
        ]
        expected = []
        for name, expression, fact, allowed in cases:
            admissible, matching = check(probe, path, fact, allowed)
            universal_admissible, violating = check(probe, path, fact, allowed, universal=True)
            if universal_admissible != admissible:
                raise ValueError(f"Admissibility changed with query polarity for {name}")
            expected.append(RoutingVerdicts(name, expression, admissible, matching, violating))
        if alloy:
            check_alloy(directory, expected)
        check_join(probe, directory, alloy=alloy)
        check_symbolic_maps(
            directory,
            probe,
            check_model=check_model,
            run_alloy=run_alloy if alloy else None,
        )
        check_access_tables(
            directory,
            probe,
            check_model=check_model,
            run_alloy=run_alloy if alloy else None,
        )
        check_worker_routing(
            directory,
            probe,
            check_model=check_model,
            run_alloy=run_alloy if alloy else None,
        )
    tools = f"Z3 {Z3_VERSION}" + (f", Alloy {ALLOY_VERSION}," if alloy else "")
    print(f"{tools} and the owned solver agreed with structural controls")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("probe", type=Path)
    parser.add_argument("--alloy", action="store_true")
    args = parser.parse_args()
    main(args.probe.resolve(strict=True), args.alloy)

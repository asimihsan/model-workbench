"""Measure owned solver phases and check the profile against the normal CLI."""

from __future__ import annotations

import argparse
import hashlib
import json
import statistics
import subprocess
from dataclasses import dataclass
from itertools import permutations
from pathlib import Path
from runpy import run_path
from typing import TYPE_CHECKING, cast

if TYPE_CHECKING:
    from structural_benchmark_records import PaxosSample, PhaseSample

STUDY = run_path(str(Path(__file__).with_name("compare-flexible-paxos.py")))
PHASES = {
    "compile",
    "target_prepare",
    "target_solve",
    "facts_prepare",
    "facts_solve",
    "decode_assignment",
    "elaborate_typed_check",
    "evaluate_typed_check",
    "materialize_instance",
}
FACTS = {"facts_prepare", "facts_solve"}
LIMIT = STUDY["OWNED_LIMIT"]


CAPACITY_SOURCE = (
    Path(__file__).resolve().parents[2] / "examples/worker-capacity/worker_capacity.model"
)
PAXOS_SCHEMA = "model-workbench/paxos-dimacs/v1"
CAPACITY_SCHEMA = "model-workbench/worker-capacity-dimacs/v1"
FAILOVER_SOURCE = (
    Path(__file__).resolve().parents[2] / "examples/failover-admission/failover_admission.model"
)
FAILOVER_SCHEMA = "model-workbench/failover-admission-dimacs/v1"


@dataclass(frozen=True)
class ClauseControl:
    scenario: str
    property: str
    facts: str
    target: str


def capacity_controls() -> tuple[ClauseControl, ...]:
    """Derive query polarity from an independent one-slot assignment oracle."""
    controls = []
    for scenario, local, eligible, witness in (
        ("BorrowAllowed", 6, 8, "Feasible"),
        ("LocalOnly", 6, 6, "Feasible"),
        ("EnoughCapacity", 7, 8, "LocalPlan"),
        ("AddCapacity", 7, 7, "Feasible"),
    ):
        legal = entirely_local = 0
        for allocation in permutations(range(eligible), 7):
            legal += 1
            entirely_local += max(allocation) < local
        facts = "sat" if legal else "unsat"
        witness_count = entirely_local if witness == "LocalPlan" else legal
        controls.extend(
            (
                ClauseControl(scenario, witness, facts, "sat" if witness_count else "unsat"),
                ClauseControl(
                    scenario,
                    "NoBorrowedWorker",
                    facts,
                    "sat" if legal > entirely_local else "unsat",
                ),
            )
        )
    return tuple(controls)


def failover_controls() -> tuple[ClauseControl, ...]:
    # Counts proven by the independent used-slot oracle in failover_admission.rs.
    # A universal target searches for a violating placement.
    return tuple(
        ClauseControl(*phase)
        for phase in (
            ("Normal", "Feasible", "sat", "sat"),
            ("Normal", "NoStandby", "sat", "unsat"),
            ("Outage", "Feasible", "sat", "sat"),
            ("Outage", "LocalPlan", "sat", "unsat"),
            ("Outage", "NoStandby", "sat", "sat"),
            ("LocalOnly", "Feasible", "unsat", "unsat"),
            ("Rezone", "Feasible", "sat", "sat"),
            ("Rezone", "NoStandby", "sat", "unsat"),
        )
    )


def require(condition: object, message: str) -> None:
    if not condition:
        raise ValueError(message)


def measure(probe: Path, revision: str, index: int, reference: PaxosSample) -> PhaseSample:
    scenario, prop = STUDY["QUERIES"][index]
    source = STUDY["SOURCE"]
    result = json.loads(
        subprocess.check_output(
            [probe, source, scenario, prop, "profile-owned", str(LIMIT)],
            timeout=150,
        )
    )
    verdict = result["outcome"].replace("_", "-")
    require(
        result["schema"] == "model-workbench/owned-structural-phase-profile/v1"
        and result["revision"] == revision
        and result["source_sha256"] == hashlib.sha256(source.read_bytes()).hexdigest()
        and (result["scenario"], result["property"], result["work_limit"])
        == (scenario, prop, str(LIMIT)),
        "profile reports a different engine, source, selection or budget",
    )
    require(verdict == reference["verdict"], "profile changed the outcome")
    require(
        all(
            work is None or all(type(value) is int for value in work.values())
            for work in result["work"].values()
        )
        and result["work"]
        == {
            phase: None if work is None else {key: int(value) for key, value in work.items()}
            for phase, work in reference["work"].items()
        },
        "profile changed deterministic work",
    )
    masks = STUDY["decode_design"](result["instance"], scenario)
    require(masks == reference["named_membership_masks"], "profile changed the typed witness")
    phases = result["phase_ns"]
    require(set(phases) == PHASES, "unknown or missing pipeline boundary")
    present = PHASES if reference["work"]["facts"] is not None else PHASES - FACTS
    require(
        all(type(phases[phase]) is int and phases[phase] >= 0 for phase in present)
        and all(phases[phase] is None for phase in PHASES - present),
        "timings must cover exactly those phases reached by the check",
    )
    outer = [result[field] for field in ("parse_ns", "check_ns")]
    require(
        all(isinstance(value, str) and value.isascii() and value.isdecimal() for value in outer),
        "invalid outer clock measurements",
    )
    parse, check = map(int, outer)
    require(sum(phases[phase] for phase in present) <= check, "inconsistent clock totals")
    return {
        "parse": parse,
        "owned_check": check,
        "phases": phases,
    }


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def dimacs_body(data: bytes) -> tuple[int, list[bytes]]:
    header, *clauses = data.splitlines()
    kind, format_name, variables, count = header.split()
    variables, count = int(variables), int(count)
    require(
        kind == b"p" and format_name == b"cnf" and variables > 0 and count == len(clauses),
        "unexpected DIMACS header or clause count",
    )
    for clause in clauses:
        literals = [int(field) for field in clause.split()]
        require(
            bool(literals)
            and literals[-1] == 0
            and all(0 < abs(literal) <= variables for literal in literals[:-1]),
            "DIMACS clause lacks a terminal zero or contains an out-of-range variable",
        )
    return variables, clauses


def retain_clauses(
    probe: Path,
    directory: Path,
    revision: str,
    identities: dict[str, str],
    references: dict[int, PaxosSample],
) -> None:
    controls = tuple(
        ClauseControl(
            scenario, prop, "sat", "sat" if references[index]["exit_code"] == 0 else "unsat"
        )
        for index, (scenario, prop) in enumerate(STUDY["QUERIES"])
    )
    export_clauses(probe, directory, revision, identities, STUDY["SOURCE"], PAXOS_SCHEMA, controls)


def export_clauses(
    probe: Path,
    directory: Path,
    revision: str,
    identities: dict[str, str],
    source: Path,
    schema: str,
    controls: tuple[ClauseControl, ...],
) -> None:
    directory.mkdir()
    records = []
    for index, control in enumerate(controls):
        scenario, prop = control.scenario, control.property
        pair = {
            phase: subprocess.check_output([probe, source, scenario, prop, phase], timeout=60)
            for phase in ("facts", "target")
        }
        variables, facts = dimacs_body(pair["facts"])
        target_variables, target = dimacs_body(pair["target"])
        require(
            variables == target_variables
            and len(target) == len(facts) + 1
            and facts == target[:-1],
            "target must append one clause to the exact facts formula",
        )
        literal, terminator = map(int, target[-1].split())
        require(0 < abs(literal) <= variables and terminator == 0, "target clause must be a unit")
        for phase, data in pair.items():
            path = directory / f"{index}-{phase}.cnf"
            path.write_bytes(data)
            records.append(
                {
                    "scenario": scenario,
                    "property": prop,
                    "phase": phase,
                    "file": path.name,
                    "variables": variables,
                    "clauses": len(facts if phase == "facts" else target),
                    "sha256": digest(path),
                    "expected": control.facts if phase == "facts" else control.target,
                }
            )
    require(
        digest(source) == identities["source_sha256"]
        and digest(probe) == identities["probe_sha256"],
        "source or executable changed during DIMACS export",
    )
    manifest = {
        "schema": schema,
        "engine_revision": revision,
        **identities,
        "inputs": records,
    }
    (directory / "manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )


def study(
    cli: Path,
    probe: Path,
    revision: str,
    trials: int,
    clauses: Path | None = None,
) -> None:
    identities = {
        "source_sha256": digest(STUDY["SOURCE"]),
        "cli_sha256": digest(cli),
        "probe_sha256": digest(probe),
    }
    references: dict[int, PaxosSample] = {}
    for index, count in enumerate(STUDY["oracle"]()):
        reference = STUDY["measure"](cli, revision, index, "owned", LIMIT)
        require(
            (reference["exit_code"], reference["verdict"])
            == ((0, "instance-found") if count else (1, "instance-not-found")),
            "ordinary owned CLI disagrees with the bounded quorum oracle",
        )
        profile = measure(probe, revision, index, reference)
        print(
            json.dumps(
                {
                    "control": index,
                    "verdict": reference["verdict"],
                    "named_membership_masks": reference["named_membership_masks"],
                    "work": reference["work"],
                    "profile": profile,
                }
            ),
            flush=True,
        )
        references[index] = reference

    # Include both the one-solve availability witness and a two-solve no-match.
    workloads = (("availability", STUDY["ROBUST"]), ("no_cross_phase_violation", 3))
    trials_by_mode: dict[str, list[dict[str, int | None]]] = {name: [] for name, _ in workloads}
    for trial in range(trials):
        for name, index in workloads if trial % 2 == 0 else reversed(workloads):
            sample = measure(probe, revision, index, references[index])
            trials_by_mode[name].append(
                {**sample["phases"], "parse": sample["parse"], "owned_check": sample["owned_check"]}
            )
            print(json.dumps({"trial": trial, "workload": name, "profile": sample}), flush=True)
    for name, samples in trials_by_mode.items():
        measurements: dict[str, dict[str, int | float] | None] = {}
        for phase, duration in samples[0].items():
            if duration is None:
                measurements[phase] = None
                continue
            # Each sample validated phase presence against the same reference.
            values = sorted(cast("int", row[phase]) for row in samples)
            measurements[phase] = {
                "median": statistics.median(values),
                "p95": values[(95 * len(values) + 99) // 100 - 1],
            }
        print(
            json.dumps({"workload": name, "trials": trials, "measurements_ns": measurements}),
            flush=True,
        )
    require(
        tuple(identities.values()) == (digest(STUDY["SOURCE"]), digest(cli), digest(probe)),
        "source or executable changed during profiling",
    )
    print(
        json.dumps(
            {
                "engine_revision": revision,
                **identities,
                "solver_mode": "scan",
                "measurement_scope": "fresh_instrumented_probe_wall_clock",
            }
        ),
        flush=True,
    )
    if clauses is not None:
        retain_clauses(probe, clauses, revision, identities, references)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("probe", type=Path)
    parser.add_argument("revision")
    parser.add_argument("--trials", type=int, default=30, choices=range(1, 31))
    exports = parser.add_mutually_exclusive_group()
    exports.add_argument("--clauses", type=Path)
    exports.add_argument("--worker-capacity-clauses", type=Path)
    exports.add_argument("--failover-admission-clauses", type=Path)
    args = parser.parse_args()
    cli, probe = args.cli.resolve(strict=True), args.probe.resolve(strict=True)
    if args.worker_capacity_clauses is not None:
        output, source, schema, controls = (
            args.worker_capacity_clauses,
            CAPACITY_SOURCE,
            CAPACITY_SCHEMA,
            capacity_controls(),
        )
    elif args.failover_admission_clauses is not None:
        output, source, schema, controls = (
            args.failover_admission_clauses,
            FAILOVER_SOURCE,
            FAILOVER_SCHEMA,
            failover_controls(),
        )
    else:
        study(cli, probe, args.revision, args.trials, args.clauses)
        raise SystemExit(0)
    identities = {
        "source_sha256": digest(source),
        "cli_sha256": digest(cli),
        "probe_sha256": digest(probe),
    }
    export_clauses(probe, output, args.revision, identities, source, schema, controls)

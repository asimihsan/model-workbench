"""Benchmark the owned selector and CaDiCaL on exact public clause inputs."""

import argparse
import hashlib
import json
import math
import os
import platform
import statistics
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path
from runpy import run_path
from tempfile import TemporaryDirectory
from typing import Any

HERE = Path(__file__).resolve().parent
PROFILE = run_path(str(HERE / "profile-flexible-paxos-phases.py"))
MEASUREMENT = run_path(str(HERE.parent.parent / "examples/authorization-scale/measure_process.py"))
STUDY = PROFILE["STUDY"]
MAX_DIMACS_BYTES = 16 * 1024 * 1024


@dataclass(frozen=True)
class Formula:
    path: Path
    digest: str
    scenario: str
    property: str
    phase: str
    variables: int
    clauses: tuple[tuple[int, ...], ...]
    expected: str
    input_schema: str = "model-workbench/paxos-dimacs/v1"


def require(condition: object, message: str) -> None:
    if not condition:
        raise ValueError(message)


def read_inputs(root: Path, revision: str, expected_sha: str) -> list[Formula]:
    path = root / "manifest.json"
    require(
        not path.is_symlink() and path.is_file() and path.stat().st_size < 65_536,
        "invalid manifest",
    )
    raw = path.read_bytes()
    require(hashlib.sha256(raw).hexdigest() == expected_sha, "wrong clause manifest digest")
    manifest = json.loads(raw)
    schema = manifest["schema"]
    if schema == PROFILE["PAXOS_SCHEMA"]:
        source = STUDY["SOURCE"]
        controls = tuple(
            PROFILE["ClauseControl"](scenario, prop, "sat", "sat" if witnesses else "unsat")
            for (scenario, prop), witnesses in zip(STUDY["QUERIES"], STUDY["oracle"](), strict=True)
        )
    elif schema == PROFILE["CAPACITY_SCHEMA"]:
        source = PROFILE["CAPACITY_SOURCE"]
        controls = PROFILE["capacity_controls"]()
    elif schema == PROFILE["FAILOVER_SCHEMA"]:
        source = PROFILE["FAILOVER_SOURCE"]
        controls = PROFILE["failover_controls"]()
    else:
        raise ValueError("unsupported public clause inventory")
    require(
        manifest["engine_revision"] == revision
        and manifest["source_sha256"] == PROFILE["digest"](source),
        "wrong clause producer or source",
    )
    rows = manifest["inputs"]
    require(len(rows) == 2 * len(controls), "wrong formula inventory")
    names = {
        f"{index}-{phase}.cnf" for index in range(len(controls)) for phase in ("facts", "target")
    }
    require(
        {entry.name for entry in root.iterdir()} == names | {"manifest.json"},
        "wrong archive members",
    )
    formulas = []
    for index, control in enumerate(controls):
        scenario, prop = control.scenario, control.property
        for offset, phase in enumerate(("facts", "target")):
            name = f"{index}-{phase}.cnf"
            row = rows[2 * index + offset]
            path = root / name
            require(
                not path.is_symlink()
                and path.is_file()
                and path.stat().st_size <= MAX_DIMACS_BYTES,
                "invalid DIMACS member",
            )
            data = path.read_bytes()
            digest = hashlib.sha256(data).hexdigest()
            variables, clauses = PROFILE["dimacs_body"](data)
            parsed = tuple(tuple(map(int, clause.split()[:-1])) for clause in clauses)
            expected = control.facts if phase == "facts" else control.target
            require(
                row
                == {
                    "scenario": scenario,
                    "property": prop,
                    "phase": phase,
                    "file": name,
                    "variables": variables,
                    "clauses": len(parsed),
                    "sha256": digest,
                    "expected": expected,
                },
                "formula differs from its query, digest, or expected scope",
            )
            if phase == "target":
                facts = formulas[-1]
                require(
                    facts.variables == variables
                    and len(parsed) == len(facts.clauses) + 1
                    and parsed[:-1] == facts.clauses
                    and len(parsed[-1]) == 1,
                    "target does not append an exact unit to the facts formula",
                )
            formulas.append(
                Formula(path, digest, scenario, prop, phase, variables, parsed, expected, schema)
            )
    return formulas


def validate_assignment(formula: Formula, bits: tuple[bool, ...]) -> None:
    require(
        len(bits) == formula.variables and all(type(bit) is bool for bit in bits),
        "solver emitted an incomplete Boolean assignment",
    )
    require(
        all(
            any(bits[abs(term) - 1] == (term > 0) for term in clause) for clause in formula.clauses
        ),
        "solver assignment violates a clause",
    )


def cadical_answer(path: Path, code: int, formula: Formula) -> str:
    lines = path.read_text(encoding="ascii").splitlines()
    verdict = {10: "sat", 20: "unsat"}.get(code)
    markers = {"sat": "s SATISFIABLE", "unsat": "s UNSATISFIABLE"}
    if verdict is None or [line for line in lines if line.startswith("s ")] != [markers[verdict]]:
        raise ValueError("unexpected CaDiCaL exit or result")
    if verdict == "sat":
        values = [int(lit) for line in lines if line.startswith("v ") for lit in line.split()[1:]]
        require(bool(values) and values.pop() == 0, "unterminated CaDiCaL assignment")
        require(
            len(values) == formula.variables
            and {abs(lit) for lit in values} == set(range(1, formula.variables + 1)),
            "CaDiCaL omitted or duplicated a variable",
        )
        ordered = sorted(values, key=abs)
        validate_assignment(formula, tuple(lit > 0 for lit in ordered))
    else:
        require(
            not any(line.startswith("v ") for line in lines), "CaDiCaL UNSAT carried an assignment"
        )
    return verdict


def owned_answer(path: Path, code: int, formula: Formula, budget: int) -> dict[str, Any]:
    row = json.loads(path.read_bytes())
    verdict = row["verdict"]
    require(
        code == 0
        and row["backend"] == "learning"
        and (row["variables"], row["clauses"]) == (formula.variables, len(formula.clauses))
        and row["work_limit"] == str(budget)
        and row["learning"]["learned_width_limit"] == 512
        and verdict in {"sat", "unsat", "unknown"},
        "unexpected owned solver receipt",
    )
    if verdict == "sat":
        require(isinstance(row["assignment"], list), "missing owned assignment")
        validate_assignment(formula, tuple(row["assignment"]))
    else:
        require(row["assignment"] is None, "owned non-SAT result carries an assignment")
    cutoff = row["learning"]["cutoff"]
    work = row["search_work"]["work"]
    require(
        (cutoff in {"work", "learned_storage"} if verdict == "unknown" else cutoff is None)
        and type(work) is int
        and 0 <= work <= budget
        and (cutoff != "work" or work == budget),
        "invalid owned work or cutoff",
    )
    return {
        "verdict": verdict,
        "work": row["search_work"],
        "cutoff": cutoff,
        "reported_wall_us": row["wall_us"],
    }


def sample(
    args: argparse.Namespace,
    backend: str,
    formula: Formula,
    temporary: Path,
) -> dict[str, Any]:
    output, errors = temporary / "stdout", temporary / "stderr"
    if backend == "owned":
        command = [args.owned, formula.path, str(args.work), "learning", "--learned-width", "512"]
    else:
        command = [args.cadical, "-q", formula.path]
    measurement = MEASUREMENT["run_process"](
        command, temporary, output, errors, args.seconds, args.rss_kib
    )
    row = asdict(measurement)
    if row["limit"] is not None:
        return {**row, "verdict": "unknown"}
    if backend == "owned":
        answer = owned_answer(output, row["exit_code"], formula, args.work)
    else:
        answer = {"verdict": cadical_answer(output, row["exit_code"], formula)}
    return {**row, **answer}


def certify(args: argparse.Namespace, formula: Formula, evidence: Path) -> dict[str, Any]:
    certificate: dict[str, Any] = {
        "clause_file": formula.path.name,
        "clause_sha256": formula.digest,
    }
    proof = evidence / f"{formula.path.stem}.drat"
    output, errors = (
        evidence / f"{formula.path.stem}.stdout",
        evidence / f"{formula.path.stem}.stderr",
    )
    run_process = MEASUREMENT["run_process"]
    generator = run_process(
        [args.cadical, "-q", "--no-binary", formula.path, proof],
        evidence,
        output,
        errors,
        args.seconds,
        args.rss_kib,
    )
    certificate["generation"] = asdict(generator)
    if generator.limit is not None:
        return {
            **certificate,
            "status": "unverified",
            "stage": "generation",
            "reason": generator.limit,
        }
    try:
        verdict = cadical_answer(output, generator.exit_code, formula)
    except ValueError as error:
        return {**certificate, "status": "unverified", "stage": "generation", "reason": str(error)}
    if verdict != "unsat" or not proof.is_file() or proof.stat().st_size == 0:
        return {
            **certificate,
            "status": "unverified",
            "stage": "generation",
            "reason": "missing_unsat_proof",
        }
    log, diagnostic = (
        evidence / f"{formula.path.stem}.check",
        evidence / f"{formula.path.stem}.check.stderr",
    )
    checker = run_process(
        [args.drat_trim, formula.path, proof],
        evidence,
        log,
        diagnostic,
        args.seconds,
        args.rss_kib,
    )
    certificate["proof_sha256"] = PROFILE["digest"](proof)
    certificate["verification"] = asdict(checker)
    if checker.limit is not None:
        return {
            **certificate,
            "status": "unverified",
            "stage": "verification",
            "reason": checker.limit,
        }
    markers = [line for line in log.read_text().splitlines() if line.startswith("s ")]
    if checker.exit_code != 0 or markers != ["s VERIFIED"]:
        return {
            **certificate,
            "status": "unverified",
            "stage": "verification",
            "reason": "proof_rejected",
        }
    return {**certificate, "status": "verified"}


def summarize(rows: list[dict[str, Any]]) -> dict[str, Any]:
    complete = [row for row in rows if row["verdict"] != "unknown"]
    summary = {"complete": len(complete), "incomplete": len(rows) - len(complete)}
    if not complete:
        return summary
    for metric in ("wall_seconds", "cpu_seconds", "peak_rss_kib"):
        values = sorted(row[metric] for row in complete)
        summary[metric] = {
            "median": statistics.median(values),
            "p95": values[math.ceil(0.95 * len(values)) - 1],
        }
    return summary


def paired_summary(samples: dict[str, list[dict[str, Any]]]) -> dict[str, Any]:
    complete = [
        (owned, cadical)
        for owned, cadical in zip(samples["owned"], samples["cadical"], strict=True)
        if owned["verdict"] != "unknown" and cadical["verdict"] != "unknown"
    ]
    return {
        "trials": [owned["trial"] for owned, _ in complete],
        "owned": summarize([owned for owned, _ in complete]),
        "cadical": summarize([cadical for _, cadical in complete]),
    }


def compare(args: argparse.Namespace) -> None:
    formulas = read_inputs(args.inputs, args.revision, args.manifest_sha256)
    tools = {"owned": args.owned, "cadical": args.cadical, "drat_trim": args.drat_trim}
    hashes = {name: getattr(args, f"{name}_sha256") for name in tools}
    require(
        all(PROFILE["digest"](path) == hashes[name] for name, path in tools.items()),
        "wrong solver or proof-checker executable digest",
    )
    version = subprocess.check_output([args.cadical, "--version"], text=True, timeout=5).strip()
    require(version == "3.1.1", "expected the pinned CaDiCaL baseline")
    cpu = min(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {cpu})
    args.output.mkdir()
    records = []
    disagreements = []
    with TemporaryDirectory(dir=args.output) as directory:
        temporary = Path(directory)
        for formula in formulas:
            samples: dict[str, list[dict[str, Any]]] = {"owned": [], "cadical": []}
            witnesses: dict[str, dict[str, int | str]] = {}
            for trial in range(args.trials):
                order = ("owned", "cadical") if trial % 2 == 0 else ("cadical", "owned")
                for backend in order:
                    row = sample(args, backend, formula, temporary)
                    if (
                        formula.input_schema == PROFILE["FAILOVER_SCHEMA"]
                        and row["verdict"] == "sat"
                        and backend not in witnesses
                    ):
                        payload = (temporary / "stdout").read_bytes()
                        filename = f"{formula.path.stem}.{backend}.sat"
                        (args.output / filename).write_bytes(payload)
                        witnesses[backend] = {
                            "file": filename,
                            "sha256": hashlib.sha256(payload).hexdigest(),
                            "trial": trial,
                        }
                    if row["verdict"] not in {formula.expected, "unknown"}:
                        disagreements.append(
                            {
                                "formula": formula.path.name,
                                "backend": backend,
                                "trial": trial,
                            }
                        )
                    samples[backend].append(
                        {
                            **row,
                            "trial": trial,
                            "cpu_seconds": row["user_seconds"] + row["system_seconds"],
                        }
                    )
            records.append(
                {
                    "formula": formula.path.name,
                    "sha256": formula.digest,
                    "scenario": formula.scenario,
                    "property": formula.property,
                    "phase": formula.phase,
                    "expected": formula.expected,
                    "samples": samples,
                    "summary": {backend: summarize(rows) for backend, rows in samples.items()},
                    "paired_summary": paired_summary(samples),
                    **(
                        {"witnesses": witnesses}
                        if formula.input_schema == PROFILE["FAILOVER_SCHEMA"]
                        else {}
                    ),
                }
            )
    proofs = [
        certify(args, formula, args.output) for formula in formulas if formula.expected == "unsat"
    ]
    require(
        PROFILE["digest"](args.inputs / "manifest.json") == args.manifest_sha256
        and all(PROFILE["digest"](formula.path) == formula.digest for formula in formulas),
        "clause inputs changed during the benchmark",
    )
    require(
        all(PROFILE["digest"](path) == hashes[name] for name, path in tools.items()),
        "solver or proof-checker executable changed during the benchmark",
    )
    report = {
        "schema": {
            PROFILE["PAXOS_SCHEMA"]: "model-workbench/paxos-same-clause-comparison/v1",
            PROFILE["CAPACITY_SCHEMA"]: "model-workbench/worker-capacity-same-clause-comparison/v1",
            PROFILE[
                "FAILOVER_SCHEMA"
            ]: "model-workbench/failover-admission-same-clause-comparison/v1",
        }[formulas[0].input_schema],
        "engine_revision": args.revision,
        "clause_manifest_sha256": args.manifest_sha256,
        "platform": platform.platform(),
        "cpu": cpu,
        "trials": args.trials,
        "work_limit_owned": args.work,
        "wall_limit_seconds": args.seconds,
        "sampled_rss_limit_kib": args.rss_kib,
        "timing_scope": "fresh process including startup, parsing, solver output and owned witness check",
        "memory_scope": "wait4 peak may include pre-exec RSS; sampled child high-water RSS is separate",
        "executables_sha256": hashes,
        "cadical_version": version,
        "formulas": records,
        "unsat_certificates": proofs,
        "disagreements": disagreements,
    }
    (args.output / "comparison.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    require(not disagreements, "solver verdict disagreement; see the comparison report")
    require(
        all(proof["status"] == "verified" for proof in proofs),
        "unverified UNSAT certificates; see the comparison report",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("revision")
    parser.add_argument("manifest_sha256")
    parser.add_argument("owned", type=Path)
    parser.add_argument("owned_sha256")
    parser.add_argument("cadical", type=Path)
    parser.add_argument("drat_trim", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--cadical-sha256", required=True)
    parser.add_argument("--drat-trim-sha256", required=True)
    parser.add_argument("--trials", type=int, default=30, choices=range(1, 31))
    parser.add_argument("--work", type=int, default=5_000_000)
    parser.add_argument("--seconds", type=int, default=10)
    parser.add_argument("--rss-kib", type=int, default=262_144)
    args = parser.parse_args()
    if min(args.work, args.seconds, args.rss_kib) <= 0:
        parser.error("positive resource limits are required")
    for name in ("inputs", "owned", "cadical", "drat_trim", "output"):
        setattr(args, name, getattr(args, name).resolve())
    compare(args)


if __name__ == "__main__":
    main()

"""Measure the native check v2 selector on public structural workloads."""

import argparse
import hashlib
import json
import math
import os
import platform
import statistics
import sys
import time
from dataclasses import asdict, dataclass
from itertools import permutations, product
from pathlib import Path
from runpy import run_path
from tempfile import TemporaryDirectory
from typing import Any, Literal

type JsonObject = dict[str, Any]
type Mode = Literal["exhaustive", "owned", "auto"]

ROOT = Path(__file__).resolve().parents[2]
RUN_PROCESS = run_path(str(ROOT / "examples/authorization-scale/measure_process.py"))["run_process"]
PAXOS_ORACLE = run_path(str(ROOT / "scripts/forgejo/compare-flexible-paxos.py"))
WITNESSES = run_path(str(Path(__file__).with_name("selection_witnesses.py")))
MODES: tuple[Mode, ...] = ("exhaustive", "owned", "auto")
ORDERS = tuple(permutations(MODES))


@dataclass(frozen=True)
class Case:
    name: str
    source: str
    scenario: str
    property: str
    verdict: str
    expected_judgement: str | None = None


PAXOS = "examples/flexible-paxos/quorums.model"
ROUTING = "examples/structural-proof/routing.model"
PUBLISHING = "examples/structural-proof/publishing.model"
CASES = (
    Case("early-witness", PAXOS, "Permissive", "BadCrossPhase", "instance_found"),
    Case("available-design", PAXOS, "Safe", "SingleFailureAvailable", "instance_found"),
    Case("cross-phase-safety", PAXOS, "Safe", "BadCrossPhase", "instance_not_found"),
    Case(
        "publication-permissions",
        PUBLISHING,
        "S",
        "Valid",
        "holds",
    ),
    Case(
        "tiny-inconsistent-facts",
        "examples/structural-proof/inconsistent.model",
        "S",
        "Valid",
        "no_admissible_configuration",
    ),
    Case("tiny-join", ROUTING, "Tiny", "OfflineRoute", "instance_not_found", "met"),
    Case("guarded-routing", ROUTING, "Guarded", "OfflineRoute", "instance_not_found", "met"),
    Case("permissive-routing", ROUTING, "Permissive", "OfflineRoute", "instance_found", "met"),
)


@dataclass(frozen=True)
class Sample:
    trial: int
    mode: Mode
    selected: str | None
    verdict: str
    wall_seconds: float
    metrics: JsonObject
    report: JsonObject | None


def require(condition: object, message: str) -> None:
    if not condition:
        raise ValueError(message)


def trial_order(trial: int) -> tuple[Mode, ...]:
    return ORDERS[trial % len(ORDERS)]


def measure(
    executable: Path,
    revision: str,
    case: Case,
    source_digest: str,
    mode: Mode,
    trial: int,
    work_limit: int,
    seconds: float,
    temporary: Path,
    *,
    default_auto: bool = False,
) -> Sample:
    solver_flags = [] if default_auto and mode == "auto" else ["--solver", mode]
    output = temporary / "check.json"
    metrics = RUN_PROCESS(
        [
            executable,
            "check",
            ROOT / case.source,
            "--scenario",
            case.scenario,
            "--property",
            case.property,
            *solver_flags,
            "--work-limit",
            str(work_limit),
            "--json-v2",
        ],
        ROOT,
        output,
        temporary / "stderr.log",
        seconds,
    )
    if metrics.limit is not None:
        return Sample(trial, mode, None, metrics.limit, metrics.wall_seconds, asdict(metrics), None)
    # These fixtures produce small reports. Reject an unexpected binary
    # before loading an unbounded document into the benchmark supervisor.
    require(output.stat().st_size <= 1_048_576, f"{case.name}/{mode}: oversized report")
    report: JsonObject = json.loads(output.read_bytes())
    verdict, selected = verify(
        report,
        revision,
        case,
        source_digest,
        mode,
        work_limit,
        metrics.exit_code,
        default_auto=default_auto,
    )
    return Sample(trial, mode, selected, verdict, metrics.wall_seconds, asdict(metrics), report)


def verify(
    report: JsonObject,
    revision: str,
    case: Case,
    source_digest: str,
    mode: Mode,
    work_limit: int,
    exit_code: int,
    *,
    default_auto: bool = False,
) -> tuple[str, str | None]:
    requested = None if default_auto and mode == "auto" else mode
    label = f"{case.name}/{mode}"
    request = report["request"]
    require(
        report["schema"] == "model-workbench/check/v2"
        and report["engine"]["revision"] == revision
        and report["source_sha256"] == source_digest
        and (request["scenario"], request["property"], request["solver"], request["work_limit"])
        == (case.scenario, case.property, requested, str(work_limit)),
        f"{label}: report identity differs from its request",
    )
    if report["status"] == "error":
        diagnostic: object = report["diagnostic"]["kind"]
        if not isinstance(diagnostic, str):
            raise ValueError(f"{label}: invalid diagnostic kind")
        expected_unsupported = case.source == PUBLISHING and mode == "exhaustive"
        require(
            (diagnostic, exit_code) == ("cutoff", 3)
            or (expected_unsupported and (diagnostic, exit_code) == ("unsupported", 2)),
            f"{label}: {diagnostic}",
        )
        return diagnostic, None
    require(report["status"] == "checked", f"{label}: unknown status")
    result = report["result"]
    selection = result["selection"]
    solver = result["solver"]
    selected: str = solver["selected"]
    evidence = result["evidence"]
    verdict: str = result["verdict"]
    require(
        (selection["scenario"], selection["property"], solver["requested"], result["work_limit"])
        == (case.scenario, case.property, requested, str(work_limit))
        and result["source_sha256"] == source_digest
        and selected in MODES[:2]
        and (mode == "auto" or mode == selected),
        f"{label}: effective request differs",
    )
    require(verdict in {case.verdict, "cutoff"}, f"{label}: unexpected verdict {verdict}")
    expected_exit = {
        "holds": 0,
        "instance_found": 0,
        "instance_not_found": 1,
        "no_admissible_configuration": 2,
        "cutoff": 3,
    }
    judgement = case.expected_judgement
    if judgement is not None and verdict == "cutoff":
        judgement = "unresolved"
    require(result["judgement"] == judgement, f"{label}: incorrect expectation judgement")
    require(
        exit_code == (0 if judgement == "met" else expected_exit[verdict]),
        f"{label}: incorrect exit {exit_code}",
    )
    instance = result["instance"]
    if selected == "owned":
        basis = evidence["basis"]
        phase = "facts" if verdict == "no_admissible_configuration" else "target"
        require(evidence["kind"] == "structural_sat", f"{label}: missing solver evidence")
        work = evidence["work"]
        phase_totals = {
            name: phase_used(work[name], work_limit)
            for name in ("target", "facts", "typed_verification", "proof_verification")
            if work[name] is not None
        }
        require(
            work["budget"]
            == {"kind": "verified", "version": 1, "used": str(sum(phase_totals.values()))}
            and sum(phase_totals.values()) <= work_limit,
            f"{label}: inconsistent work receipt",
        )
        completed_phases = {
            "holds": {"target", "facts", "typed_verification", "proof_verification"},
            "instance_found": {"target", "typed_verification"},
            "instance_not_found": {"target", "facts", "typed_verification", "proof_verification"},
            "no_admissible_configuration": {"target", "facts", "proof_verification"},
        }
        if verdict in completed_phases:
            require(
                set(phase_totals) == completed_phases[verdict],
                f"{label}: missing or unexpected work phases",
            )
        if verdict in {"holds", "instance_not_found", "no_admissible_configuration"}:
            require(
                basis == {"kind": "checked_contradiction", "phase": phase}
                and phase_totals.get("proof_verification", 0) > 0,
                f"{label}: missing independently checked contradiction",
            )
        elif verdict == "instance_found":
            require(basis["kind"] == "typed_target_witness", f"{label}: missing typed witness")
        else:
            require(basis["kind"] == "incomplete", f"{label}: cutoff contains definitive evidence")
        require(
            (instance is not None)
            == (verdict in {"instance_found", "instance_not_found", "holds"}),
            f"{label}: wrong configuration availability",
        )
    else:
        kind = (
            "exhaustive_no_instance" if verdict == "no_admissible_configuration" else "exhaustive"
        )
        require(evidence["kind"] == kind, f"{label}: missing exhaustive evidence")
    if verdict in {"cutoff", "no_admissible_configuration"}:
        require(instance is None, f"{label}: unexpected configuration")
    if verdict == "instance_found":
        require(instance is not None, f"{label}: missing configuration")
    if instance is not None and case.source == PAXOS:
        design = PAXOS_ORACLE["decode_design"](instance, case.scenario)
        require(
            PAXOS_ORACLE["matches"](design, case.property) == (verdict == "instance_found"),
            f"{label}: configuration disagrees with the quorum oracle",
        )
    if instance is not None and case.source == ROUTING:
        WITNESSES["verify_routing"](instance, case.scenario, verdict == "instance_found")
    if instance is not None and case.source == PUBLISHING:
        WITNESSES["verify_publication"](instance)
    return verdict, selected


def phase_used(record: JsonObject, budget: int) -> int:
    used, limit = record.get("used"), record.get("limit")
    if not isinstance(used, str) or not isinstance(limit, str):
        raise TypeError("missing decimal phase work")
    used_value, limit_value = int(used), int(limit)
    require(
        used == str(used_value)
        and limit == str(limit_value)
        and 0 <= used_value <= limit_value <= budget,
        "invalid phase work",
    )
    return used_value


def summarize(samples: list[Sample], expected: str) -> JsonObject:
    groups = {mode: [sample for sample in samples if sample.mode == mode] for mode in MODES}
    summary: JsonObject = {}
    for mode, group in groups.items():
        complete = [row for row in group if row.verdict == expected]
        sampled_peaks = [
            row.metrics["sampled_child_peak_kib"]
            for row in complete
            if row.metrics["sampled_child_peak_kib"] is not None
        ]
        summary[mode] = {
            "completed": len(complete),
            "results": sorted({row.verdict for row in group}),
            "wall_seconds": distribution([row.wall_seconds for row in complete]),
            "cpu_seconds": distribution(
                [row.metrics["user_seconds"] + row.metrics["system_seconds"] for row in complete]
            ),
            "peak_rss_kib": distribution([row.metrics["peak_rss_kib"] for row in complete]),
            "sampled_child_peak_rss_kib": {
                **distribution(sampled_peaks),
                "samples": len(sampled_peaks),
            },
        }
    pairs = {(sample.trial, sample.mode): sample for sample in samples}
    penalties = []
    missed = []
    for automatic in groups["auto"]:
        explicit = [
            row.wall_seconds
            for mode in MODES[:2]
            if (row := pairs[(automatic.trial, mode)]).verdict == expected
        ]
        if explicit:
            if automatic.verdict == expected:
                penalties.append(automatic.wall_seconds / min(explicit))
            else:
                missed.append(automatic.trial)
    return {
        "modes": summary,
        "median_selection_penalty": statistics.median(penalties) if penalties else None,
        "auto_missed_completions": missed,
    }


def distribution(values: list[float]) -> JsonObject:
    ordered = sorted(values)
    return {
        "median": statistics.median(ordered) if ordered else None,
        "p95": ordered[math.ceil(len(ordered) * 0.95) - 1] if ordered else None,
    }


def child_wall_allowance(seconds: int, deadline: float | None) -> float:
    if deadline is None:
        return seconds
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise TimeoutError("structural solver selection campaign reached its wall limit")
    return min(seconds, remaining)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("engine_revision")
    parser.add_argument("output", type=Path)
    parser.add_argument("--trials", type=int, default=30)
    parser.add_argument("--work-limit", type=int, action="append", dest="work_limits")
    parser.add_argument("--wall-seconds", type=int, default=15)
    parser.add_argument("--campaign-wall-seconds", type=int)
    parser.add_argument("--default-auto", action="store_true")
    args = parser.parse_args()
    limits = args.work_limits or [5_000_000, 500_000_000]
    if (
        not args.engine_revision.isascii()
        or len(args.engine_revision) != 40
        or any(digit not in "0123456789abcdef" for digit in args.engine_revision)
    ):
        parser.error("expected the exact 40-digit engine revision")
    if platform.system() != "Linux":
        parser.error("the per-child CPU and RSS sampler requires Linux")
    if (
        args.trials < 1
        or args.wall_seconds < 1
        or (args.campaign_wall_seconds is not None and args.campaign_wall_seconds < 1)
        or any(not 0 <= limit < 1 << 64 for limit in limits)
    ):
        parser.error("use positive trials and wall limits and unsigned 64-bit work limits")
    if args.output.exists() or args.output.is_symlink():
        parser.error("output must be a new file")
    executable = args.executable.resolve(strict=True)
    with executable.open("rb") as binary:
        binary_digest = hashlib.file_digest(binary, "sha256").hexdigest()
    source_digests = {
        case.source: hashlib.sha256((ROOT / case.source).read_bytes()).hexdigest() for case in CASES
    }
    deadline = (
        None
        if args.campaign_wall_seconds is None
        else time.monotonic() + args.campaign_wall_seconds
    )

    with TemporaryDirectory(dir=args.output.parent) as directory:
        temporary = Path(directory)
        capability = next(case for case in CASES if case.name == "tiny-inconsistent-facts")
        control_digest = source_digests[capability.source]
        control = measure(
            executable,
            args.engine_revision,
            capability,
            control_digest,
            "owned",
            0,
            1_000_000,
            child_wall_allowance(args.wall_seconds, deadline),
            temporary,
        )
        child_wall_allowance(args.wall_seconds, deadline)
        require(
            control.selected == "owned" and control.verdict == capability.verdict,
            "the binary did not demonstrate a checked owned contradiction on the capability control",
        )
        staged = temporary / "benchmark.json"
        with staged.open("x") as output:
            header = {
                "schema": "model-workbench/structural-selection-benchmark/v1",
                "engine_revision": args.engine_revision,
                "executable_sha256": binary_digest,
                "runner": {
                    "system": platform.system(),
                    "machine": platform.machine(),
                    "release": platform.release(),
                },
                "memory_scope": "wait4 peak may include pre-exec RSS; sampled child peak is separate",
                "trials_per_mode": args.trials,
                "wall_seconds_limit": args.wall_seconds,
                "campaign_wall_seconds_limit": args.campaign_wall_seconds,
                "capability_control": asdict(control),
            }
            if args.default_auto:
                header["auto_request"] = "default"
            output.write(json.dumps(header)[:-1] + ',"measurements":[\n')
            for index, (case, limit) in enumerate(product(CASES, limits)):
                digest = source_digests[case.source]
                print(f"Measuring {case.name} at {limit} work units", file=sys.stderr, flush=True)
                samples = []
                for trial in range(args.trials):
                    for mode in trial_order(trial):
                        samples.append(
                            measure(
                                executable,
                                args.engine_revision,
                                case,
                                digest,
                                mode,
                                trial,
                                limit,
                                child_wall_allowance(args.wall_seconds, deadline),
                                temporary,
                                default_auto=args.default_auto,
                            )
                        )
                require(
                    hashlib.sha256((ROOT / case.source).read_bytes()).hexdigest() == digest,
                    f"{case.name}: model changed during measurement",
                )
                if index:
                    output.write(",\n")
                json.dump(
                    {
                        "case": asdict(case),
                        "source_sha256": digest,
                        "work_limit": str(limit),
                        "samples": [asdict(sample) for sample in samples],
                        "summary": summarize(samples, case.verdict),
                    },
                    output,
                )
            output.write("\n]}\n")
        with executable.open("rb") as binary:
            require(
                hashlib.file_digest(binary, "sha256").hexdigest() == binary_digest,
                "binary changed during measurement",
            )
        child_wall_allowance(args.wall_seconds, deadline)
        os.link(staged, args.output)


if __name__ == "__main__":
    main()

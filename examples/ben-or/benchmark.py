"""Measure fresh native checks and strict replay under the tutorial's three budgets."""

import argparse
import hashlib
import json
import re
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path
from statistics import median
from typing import Any

from check_one_round import FIXED_CASES, FULL_CASES, Case, require, validate_trace
from check_thresholds import sensitivity_arguments, verify_sensitivity
from check_two_rounds import SETTINGS, verify_trace
from measure_process import Measurement, run_process
from receive_oracle import NODES, explore
from scheduled_oracle import explore as explore_schedule


@dataclass(frozen=True)
class Trial:
    tier: str
    file: str
    scenario: str
    property: str
    verdict: str
    work_limit: int
    states: int | None = None
    named_edges: int | None = None

    @property
    def name(self) -> str:
        return f"{self.scenario}-{self.property}"


def one_round(case: Case, tier: str, limit: int) -> Trial:
    graph_pairs = []
    if case.verdict == "holds":
        free = sorted(set(NODES) - case.policy.faulty)
        assignments = (
            [
                frozenset(node for index, node in enumerate(free) if mask & (1 << index))
                for mask in range(1 << len(free))
            ]
            if tier == "exhaustive"
            else [frozenset("AB")]
        )
        for ones in assignments:
            graph = explore(case.policy, ones)
            require(not graph.disagreements, f"Oracle found disagreement for {case.scenario}")
            graph_pairs.append((graph.states, graph.edges))

    return Trial(
        tier,
        "one_round.model",
        case.scenario,
        case.property,
        case.verdict,
        limit,
        sum(states for states, _ in graph_pairs) if graph_pairs else None,
        sum(edges for _, edges in graph_pairs) if graph_pairs else None,
    )


def inventory() -> tuple[Trial, ...]:
    schedule = "OriginalDecisionSchedule"
    scheduled = explore_schedule(SETTINGS[schedule])
    require(scheduled.agreement, "Oracle found disagreement under original thresholds")
    return (
        Trial(
            "interactive",
            "two_round_schedules.model",
            schedule,
            "Agreement",
            "holds",
            5_000_000,
            scheduled.states,
            scheduled.named_edges,
        ),
        Trial(
            "interactive",
            "two_round_schedules.model",
            "RelaxedDecision",
            "Agreement",
            "violation",
            5_000_000,
        ),
        Trial(
            "interactive",
            "two_round_schedules.model",
            "RelaxedEndorsement",
            "Finality",
            "violation",
            5_000_000,
        ),
        one_round(FIXED_CASES[0], "fixed", 25_000_000),
        one_round(FIXED_CASES[3], "fixed", 25_000_000),
        one_round(FULL_CASES[0], "exhaustive", 1_000_000_000),
        one_round(FULL_CASES[2], "exhaustive", 1_000_000_000),
    )


def sha(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read_report(path: Path) -> dict[str, Any]:
    return json.loads(path.read_bytes())


def timing(
    directory: Path, name: str, command: list[str | Path], seconds: int, *, expected_exit: int = 0
) -> Measurement:
    stdout, stderr = (directory / f"{name}.{extension}" for extension in ("stdout", "stderr"))
    result = run_process(command, directory, stdout, stderr, seconds, 768 * 1024)
    (directory / f"{name}.measurement.json").write_text(json.dumps(asdict(result)) + "\n")
    require(
        result.limit is None and result.exit_code == expected_exit,
        f"Incomplete {directory.name}/{name}: {result}",
    )
    return result


def sample(cli: Path, root: Path, trial: Trial, repetition: int, revision: str) -> dict[str, Any]:
    directory = root / f"{repetition:02}-{trial.name}"
    directory.mkdir()
    model = root / trial.file
    trace = directory / "witness.json"
    check = timing(
        directory,
        "check",
        [
            cli,
            "check",
            model,
            "--scenario",
            trial.scenario,
            "--property",
            trial.property,
            "--solver",
            "exhaustive",
            "--work-limit",
            str(trial.work_limit),
            "--json",
            "--trace",
            trace,
        ],
        60,
    )
    report = read_report(directory / "check.stdout")
    result = report["result"]
    digest = sha(model)
    selection = result["selection"]
    require(
        report["schema"] == "model-workbench/check/v2"
        and report["engine"]["revision"] == revision
        and result["source_sha256"] == digest
        and selection["scenario"] == trial.scenario
        and selection["property"] == trial.property
        and result["verdict"] == trial.verdict
        and result["judgement"] == "met"
        and result["work_limit"] == str(trial.work_limit),
        f"Wrong result for {trial.name}",
    )
    stats = result["evidence"]["stats"]
    replay = None
    if trial.verdict == "violation":
        require(
            report["trace"]["status"] == "saved" and report["trace"]["sha256"] == sha(trace),
            "Invalid trace receipt",
        )
        witness = read_report(trace)
        if trial.file == "two_round_schedules.model":
            verify_trace(witness, trial.scenario, trial.property, digest)
        else:
            case = next(
                case
                for case in FIXED_CASES
                if (case.scenario, case.property) == (trial.scenario, trial.property)
            )
            validate_trace(witness, case, digest)
        replay = timing(directory, "replay", [cli, "replay", model, trace], 30)
    else:
        require(
            stats["states"] == str(trial.states) and stats["named_edges"] == str(trial.named_edges),
            f"Oracle graph changed for {trial.name}",
        )
    return {
        "case": trial.name,
        "trial": repetition,
        "source_sha256": digest,
        "stats": stats,
        "check": asdict(check),
        "replay": asdict(replay) if replay is not None else None,
    }


def sensitivity_sample(cli: Path, output: Path, repetition: int) -> dict[str, Any]:
    directory = output / f"{repetition:02}-sensitivity"
    traces = directory / "traces"
    traces.mkdir(parents=True)
    model = output / "one_round.model"
    run = timing(
        directory, "matrix", [cli, *sensitivity_arguments(model, traces)], 60, expected_exit=1
    )
    report = read_report(directory / "matrix.stdout")
    derived, trace = verify_sensitivity(report, model, traces)
    replay = timing(directory, "replay", [cli, "replay", derived, trace], 30)
    return {
        "trial": repetition,
        "matrix": asdict(run),
        "replay": asdict(replay),
        "charged_work": report["charged_work"],
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("revision")
    parser.add_argument("output", type=Path)
    parser.add_argument("--trials", type=int, default=5)
    args = parser.parse_args()
    require(
        re.fullmatch(r"[a-f0-9]{40}", args.revision) is not None, "Expected exact engine revision"
    )
    require(1 <= args.trials <= 30, "Choose between 1 and 30 trials")
    cli = args.cli.resolve(strict=True)
    binary_sha = sha(cli)
    version = subprocess.check_output([cli, "--version"], text=True, timeout=10).strip()
    require(version.endswith(f"(revision {args.revision})"), "Expected revision-stamped CLI")

    cases = inventory()
    output = args.output.resolve()
    output.mkdir()
    for name in {case.file for case in cases}:
        (output / name).write_bytes((Path(__file__).parent / name).read_bytes())
    runs = []
    sensitivity_runs = []
    for repetition in range(args.trials):
        if repetition % 2:
            sensitivity_runs.append(sensitivity_sample(cli, output, repetition))
        for case in cases if repetition % 2 == 0 else reversed(cases):
            runs.append(sample(cli, output, case, repetition, args.revision))
        if not repetition % 2:
            sensitivity_runs.append(sensitivity_sample(cli, output, repetition))
    require(sha(cli) == binary_sha, "CLI bytes changed during benchmark")
    medians = {
        case.name: median(row["check"]["wall_seconds"] for row in runs if row["case"] == case.name)
        for case in cases
    }
    report = {
        "revision": args.revision,
        "version": version,
        "binary_sha256": binary_sha,
        "trial_count": args.trials,
        "cases": [asdict(case) for case in cases],
        "runs": runs,
        "sensitivity_runs": sensitivity_runs,
        "median_wall_seconds": medians,
    }
    (output / "native.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()

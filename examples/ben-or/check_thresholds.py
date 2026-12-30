"""Qualify the one-round sensitivity matrix and both single-guard repairs."""

import argparse
import hashlib
import json
import subprocess
from dataclasses import replace
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from check_one_round import (
    FIXED_CASES,
    FIXED_ONES,
    MODEL,
    Case,
    atom,
    fields,
    require,
    run_check,
    state,
    validate_bindings,
    validate_trace,
)
from receive_oracle import Command, explore, successors

BASELINE, EARLY_ENDORSE, EARLY_DECIDE, EARLY_BOTH = FIXED_CASES[:4]
LIMIT = "70000000"


def first_blocked(trace: dict[str, Any], alternative: Case) -> tuple[int, Command]:
    witness = trace["payload"]["witness"]
    previous = state(witness["initial"])
    for call, step in enumerate(witness["steps"], start=1):
        action = step["action"]
        if not isinstance(action, str):
            msg = f"Invalid action at call {call}"
            raise TypeError(msg)
        command = action, atom(step["arguments"][0]["value"], "Replica")
        target = successors(previous, alternative.policy, FIXED_ONES).get(command)
        if target is None:
            return call, command
        require(
            target == state(step["destination"]), f"Repair changes the state before call {call}"
        )
        previous = target
    msg = f"{alternative.scenario} did not block the recorded disagreement"
    raise ValueError(msg)


def capture(cli: Path, directory: Path, *args: str, expected_exit: int = 0) -> dict[str, Any]:
    run = subprocess.run(
        [str(cli), *args], cwd=directory, capture_output=True, check=False, timeout=180
    )
    require(
        run.returncode == expected_exit,
        f"{args[0]} exited {run.returncode}: {run.stderr.decode(errors='replace')}",
    )
    return json.loads(run.stdout)


def compare(cli: Path, directory: Path, trace_path: Path, trace: dict[str, Any]) -> None:
    digest = hashlib.sha256(MODEL.read_bytes()).hexdigest()
    for case, expected in (
        (EARLY_DECIDE, (5, ("endorseZero", "A"))),
        (EARLY_ENDORSE, (9, ("decideZero", "A"))),
    ):
        call, (action, replica) = first_blocked(trace, case)
        require((call, (action, replica)) == expected, f"Walkthrough changed in {case.scenario}")
        graph = explore(case.policy, FIXED_ONES)
        require(not graph.disagreements and graph.everyone, f"Oracle rejected {case.scenario}")
        report = capture(
            cli,
            directory,
            "contrast",
            str(MODEL),
            "--mode",
            "behavior",
            "--property",
            "Agreement",
            "--baseline",
            EARLY_BOTH.scenario,
            "--alternative",
            case.scenario,
            "--baseline-trace",
            str(trace_path),
            "--work-limit",
            LIMIT,
            "--json",
        )
        require(report["schema"] == "model-workbench/contrast/v1", "Wrong contrast report schema")
        require(report["source_sha256"] == digest, "Wrong contrast source")
        require(report["status"] == "complete", f"Incomplete contrast: {report}")
        expected_request = {
            "mode": "behavior",
            "property": "Agreement",
            "baseline": EARLY_BOTH.scenario,
            "alternative": case.scenario,
            "baseline_origin": "supplied",
            "work_limit": LIMIT,
        }
        require(
            all(report["request"][key] == value for key, value in expected_request.items()),
            "Wrong contrast request",
        )
        baseline = report["baseline"]
        require(baseline["scenario"] == EARLY_BOTH.scenario, "Wrong contrast baseline")
        require(
            baseline["origin"] == "supplied" and baseline["replay"]["status"] == "verified",
            "Contrast did not verify the supplied trace",
        )
        require(
            baseline["replay"]["sha256"] == hashlib.sha256(trace_path.read_bytes()).hexdigest(),
            "Contrast replayed different trace bytes",
        )
        assessment = report["assessment"]
        require(
            assessment["disposition"] == "blocked", f"Unexpected contrast disposition: {assessment}"
        )
        path = assessment["path"]
        blocked = path["blocked_step"]
        require(
            path["completed_steps"] == call - 1
            and blocked["source_state"] == call - 1
            and blocked["call"] == call
            and blocked["action"] == action
            and atom(blocked["arguments"][0]["value"], "Replica") == replica,
            f"Oracle and contrast disagree on the first blocked call: {blocked}",
        )
        alternative = report["alternative"]
        require(alternative["scenario"] == case.scenario, "Wrong contrast alternative")
        result = alternative["result"]
        require(result["verdict"] == "holds", f"Independent check failed: {result}")
        selection = result["selection"]
        require(
            selection["scenario"] == case.scenario and selection["property"] == case.property,
            "Wrong independent contrast selection",
        )
        validate_bindings(fields(selection["bindings"]), case)
        require(
            result["stats"]["states"] == str(graph.states)
            and result["stats"]["named_edges"] == str(graph.edges),
            f"Oracle and independent contrast check disagree: {result}",
        )
        print(case.scenario, "blocks", call, f"{action}({replica})", "and holds independently")


def sensitivity_arguments(model: Path, evidence: Path) -> list[str]:
    return [
        "sensitivity",
        str(model),
        "--scenario",
        BASELINE.scenario,
        "--property",
        "Agreement",
        "--rules",
        "strictEndorse,strictDecide",
        "--pairs",
        "--work-limit",
        LIMIT,
        "--cell-work-limit",
        "25000000",
        "--trace-dir",
        str(evidence),
        "--json-v1",
    ]


def sensitivity(cli: Path, directory: Path) -> None:
    evidence_dir = directory / "sensitivity"
    evidence_dir.mkdir()
    report = capture(cli, directory, *sensitivity_arguments(MODEL, evidence_dir), expected_exit=1)
    model_path, trace_path = verify_sensitivity(report, MODEL, evidence_dir)
    subprocess.run([str(cli), "replay", str(model_path), str(trace_path)], check=True, timeout=30)
    print("Agreement holds with each single safeguard removal and fails with both removed")


def verify_sensitivity(
    report: dict[str, Any], model: Path, evidence_dir: Path
) -> tuple[Path, Path]:
    require(report["schema"] == "model-workbench/rule-sensitivity/v1", "Wrong sensitivity schema")
    expected = {
        (): BASELINE,
        ("strictDecide",): EARLY_DECIDE,
        ("strictEndorse",): EARLY_ENDORSE,
        ("strictDecide", "strictEndorse"): EARLY_BOTH,
    }
    require(len(report["rows"]) == len(expected), "Wrong sensitivity row count")
    paired: tuple[Path, Path] | None = None
    for row in report["rows"]:
        identity = row["identity"]
        require(identity["scenario"] == BASELINE.scenario, "Wrong sensitivity scenario")
        require(
            identity["source_sha256"] == hashlib.sha256(model.read_bytes()).hexdigest(),
            "Wrong original sensitivity source",
        )
        case = expected.pop(tuple(identity["removed"]))
        require(identity["properties"] == ["Agreement"], "Wrong sensitivity query inventory")
        require(len(row["cells"]) == 1, "Wrong sensitivity query count")
        cell = row["cells"][0]
        selection = cell["selection"]
        require(
            selection["model"] == "BenOrOneRound"
            and selection["scenario"] == identity["derived_scenario"]
            and selection["property"] == case.property,
            "Wrong sensitivity cell selection",
        )
        validate_bindings(fields(selection["bindings"]), case)
        graph = explore(case.policy, FIXED_ONES)
        violation = graph.disagreements > 0
        require(
            cell["property"] == "Agreement" and cell["status"] == case.verdict,
            f"Wrong sensitivity verdict: {cell}",
        )
        require(violation == (case.verdict == "violation"), f"Oracle disagrees: {case}")
        require(
            cell["interaction"] == ("joint_violation" if violation else None),
            f"Wrong paired-safeguard assessment: {cell}",
        )
        if violation:
            evidence = cell["evidence"]
            require(
                evidence["status"] == "verified" and evidence["artifact_error"] is None,
                "Paired failure is missing verified evidence",
            )
            require(
                evidence["model_file"] == "003.model"
                and evidence["trace_file"] == "003-000.trace.json",
                "Walkthrough sensitivity artifact names changed",
            )
            model_path = evidence_dir / "003.model"
            trace_path = evidence_dir / "003-000.trace.json"
            digest = hashlib.sha256(model_path.read_bytes()).hexdigest()
            require(digest == identity["derived_source_sha256"], "Wrong derived sensitivity source")
            trace_data = trace_path.read_bytes()
            require(
                hashlib.sha256(trace_data).hexdigest() == evidence["trace_sha256"],
                "Wrong published sensitivity trace digest",
            )
            trace = json.loads(trace_data)
            validate_trace(trace, replace(case, scenario=identity["derived_scenario"]), digest)
            paired = model_path, trace_path
    if paired is None:
        msg = "Sensitivity produced no pairwise failure"
        raise ValueError(msg)
    return paired


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    cli = parser.parse_args().cli.resolve(strict=True)
    with TemporaryDirectory(prefix="workbench-ben-or-thresholds-") as scratch:
        directory = Path(scratch)
        path = directory / "both-thresholds.trace.json"
        code, report = run_check(cli, EARLY_BOTH, 25_000_000, path)
        require(
            code == 0 and report["result"]["verdict"] == "violation", "Missing original failure"
        )
        trace = json.loads(path.read_bytes())
        validate_trace(trace, EARLY_BOTH, hashlib.sha256(MODEL.read_bytes()).hexdigest())
        compare(cli, directory, path, trace)
        sensitivity(cli, directory)


if __name__ == "__main__":
    main()

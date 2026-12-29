"""Measure fixed receive schedules with independent replica progression."""

import argparse
import json
import os
import re
import subprocess
from dataclasses import asdict
from pathlib import Path
from time import monotonic
from typing import Any

from benchmark import read_report, sha, timing
from check_one_round import require
from check_rounds import MODEL, SCHEDULE, SCOPES, check_selection, reference, verify
from measure_process import run_process

BASE = 50_000_000
EXTENDED = 700_000_000
LARGE = ("ThreeOrdered", "ThreeFree", "ThreeAll")


def sample(
    cli: Path,
    root: Path,
    revision: str,
    name: str,
    prop: str,
    limit: int,
    *,
    retain_cutoff: bool = False,
) -> dict[str, Any]:
    directory = root / f"{name}-{prop}-{limit}"
    directory.mkdir()
    model = root / MODEL.name
    path = directory / "witness.json"
    command = [
        cli,
        "check",
        model,
        "--scenario",
        name,
        "--property",
        prop,
        "--solver",
        "exhaustive",
        "--work-limit",
        str(limit),
        "--json",
    ]
    witness = prop != "Agreement" or name in {"WeakTwo", "WeakThree"}
    if witness:
        command.extend(["--trace", path])
    partial = limit == BASE and name in LARGE and prop == "Agreement"
    stdout, stderr = directory / "check.stdout", directory / "check.stderr"
    if retain_cutoff:
        check = run_process(command, directory, stdout, stderr, 60, 768 * 1024)
        (directory / "check.measurement.json").write_text(json.dumps(asdict(check)) + "\n")
        if check.limit is not None:
            return {
                "scenario": name,
                "property": prop,
                "work_limit": limit,
                "verdict": "unresolved" if check.limit == "rss_inconclusive" else "cutoff",
                "check": asdict(check),
            }
    else:
        check = timing(directory, "check", command, 60, expected_exit=3 if partial else 0)
    start = monotonic()
    report = read_report(stdout)
    require(
        report["schema"] == "model-workbench/check/v2"
        and report["status"] == "checked"
        and report["engine"]["revision"] == revision
        and report["source_sha256"] == sha(MODEL),
        "Wrong benchmark identity",
    )
    result = report["result"]
    verify(result, name, prop, limit, sha(MODEL), retain_cutoff=retain_cutoff)
    cutoff = result["verdict"] == "cutoff"
    require(check.exit_code == (3 if cutoff else 0), "Exit status disagrees with result")
    require(retain_cutoff or cutoff == partial, "Reassess the measured scope boundary")
    replay = None
    if witness and not cutoff:
        payload = read_report(path)["payload"]
        check_selection(payload, name, prop)
        require(
            report["trace"]["status"] == "saved"
            and report["trace"]["sha256"] == sha(path)
            and payload["source_sha256"] == sha(MODEL)
            and payload["witness"] == result["evidence"]["witness"],
            "Incorrect trace receipt",
        )
    validation_seconds = monotonic() - start
    if witness and not cutoff:
        replay = asdict(timing(directory, "replay", [cli, "replay", model, path], 30))
    return {
        "scenario": name,
        "property": prop,
        "work_limit": limit,
        "verdict": result["verdict"],
        "stats": result["evidence"]["stats"],
        "check": asdict(check),
        "replay": replay,
        **({"validation_seconds": validation_seconds} if retain_cutoff else {}),
    }


def challenge(cli: Path, root: Path, revision: str) -> None:
    before = "decision[p] == Pending and decides"
    source = MODEL.read_text()
    require(source.count(before) == 2, "Unexpected decision update sites")
    mutant = root / "overwrite.model"
    mutant.write_text(source.replace(before, "decides"))
    timing(
        root,
        "overwrite",
        [
            cli,
            "check",
            mutant,
            "--scenario",
            "WeakTwo",
            "--property",
            "KeptDecision",
            "--solver",
            "exhaustive",
            "--work-limit",
            str(BASE),
            "--json",
        ],
        60,
        expected_exit=1,
    )
    report = read_report(root / "overwrite.stdout")
    result = report["result"]
    check_selection(result["selection"], "WeakTwo", "KeptDecision")
    states, edges, _ = reference(SCOPES["WeakTwo"])
    stats = result["evidence"]["stats"]
    require(
        report["engine"]["revision"] == revision
        and result["source_sha256"] == sha(mutant)
        and result["verdict"] == "unreachable"
        and result["judgement"] == "unmet"
        and stats["states"] == str(states)
        and stats["named_edges"] == str(edges),
        "Overwritten decision escaped the persistence check",
    )


def check_completion_boundary(
    cli: Path, root: Path, revision: str, completed: dict[str, Any]
) -> list[dict[str, Any]]:
    require(completed["verdict"] == "holds", "Expected a completed ThreeFree baseline")
    stats = completed["stats"]
    work = int(stats["work"])
    require(1 < work <= EXTENDED, "Invalid ThreeFree baseline work")
    # The baseline may have completed at EXTENDED. Keep each run's
    # receipt in its own directory, even when the requested limits coincide.
    boundary = root / "boundary"
    boundary.mkdir()
    (boundary / MODEL.name).write_bytes((root / MODEL.name).read_bytes())
    runs = []
    for limit, verdict, exit_code in ((work - 1, "cutoff", 3), (work, "holds", 0)):
        row = sample(cli, boundary, revision, "ThreeFree", "Agreement", limit, retain_cutoff=True)
        require(
            row["check"]["limit"] is None
            and row["check"]["exit_code"] == exit_code
            and row["verdict"] == verdict
            and row["stats"]["work"] == str(limit),
            f"Wrong ThreeFree completion boundary at {limit} units",
        )
        runs.append(row)
    require(runs[1]["stats"] == stats, "Exact budget changed the completed traversal")
    return runs


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("revision")
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--completion-boundary",
        action="store_true",
        help="Check ThreeFree at and one work unit below its measured completion boundary",
    )
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    version = subprocess.check_output([cli, "--version"], text=True, timeout=10).strip()
    require(
        re.fullmatch("[0-9a-f]{40}", args.revision) is not None
        and version.endswith(f"(revision {args.revision})"),
        "Expected exact revision",
    )
    os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})
    binary = sha(cli)
    output = args.output.resolve()
    output.mkdir()
    model = output / MODEL.name
    model.write_bytes(MODEL.read_bytes())
    if args.completion_boundary:
        baseline = sample(cli, output, args.revision, "ThreeFree", "Agreement", EXTENDED)
        boundary = check_completion_boundary(cli, output, args.revision, baseline)
        require(
            sha(cli) == binary
            and sha(model) == sha(output / "boundary" / MODEL.name) == sha(MODEL),
            "Changed benchmark input",
        )
        report = {
            "revision": args.revision,
            "binary_sha256": binary,
            "source_sha256": sha(model),
            "baseline": baseline,
            "boundary": boundary,
        }
        (output / "completion-boundary.json").write_text(json.dumps(report, indent=2) + "\n")
        return
    runs = [sample(cli, output, args.revision, name, prop, BASE) for name, prop in SCHEDULE]
    runs.extend(sample(cli, output, args.revision, name, "Agreement", EXTENDED) for name in LARGE)
    challenge(cli, output, args.revision)
    require(sha(cli) == binary and sha(model) == sha(MODEL), "Changed benchmark input")
    report = {
        "revision": args.revision,
        "binary_sha256": binary,
        "source_sha256": sha(model),
        "seconds_per_check": 60,
        "rss_kib": 768 * 1024,
        "runs": runs,
    }
    (output / "rounds.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()

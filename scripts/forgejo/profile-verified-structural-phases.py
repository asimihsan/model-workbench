"""Verify repeated owned phase measurements against the exact native CLI."""

import argparse
import hashlib
import json
import subprocess
from pathlib import Path
from runpy import run_path
from typing import Any

type Record = dict[str, Any]

BENCH = run_path(str(Path(__file__).with_name("compare-structural-selection.py")))
CASES = ("available-design", "cross-phase-safety", "tiny-inconsistent-facts", "guarded-routing")
LIMIT = 500_000_000
REPEATS = 30


def require(condition: object, message: str) -> None:
    if not condition:
        raise ValueError(message)


def verify(profile: Record, reference: Record) -> None:
    baseline = reference["evidence"]
    work = baseline["work"]
    observed = profile["evidence"]
    phase_names = {"elaborate_query", "compile", "target_prepare", "target_solve"}
    if work["facts"] is not None:
        phase_names.update(("facts_prepare", "facts_solve"))
    if work["typed_verification"] is not None:
        phase_names.update(
            (
                "decode_assignment",
                "elaborate_typed_check",
                "evaluate_typed_check",
                "materialize_instance",
            )
        )
    if work["proof_verification"] is not None:
        phase_names.add("proof_check")
    require(
        observed["outcome"] == reference["verdict"]
        and observed["instance"] == reference["instance"]
        and observed["cutoff"] is None
        and observed["contradiction"] == baseline["basis"].get("phase")
        and observed["retained_proof"] is False
        and observed["work"]
        == {
            phase: None
            if work[phase] is None
            else {field: int(work[phase][field]) for field in ("used", "limit")}
            for phase in ("target", "facts", "typed_verification", "proof_verification")
        },
        "the profile changed verified evidence",
    )
    require(len(profile["samples"]) == REPEATS, "profile omitted trials")
    for sample in profile["samples"]:
        times = {name: ns for name, ns in sample["phase_ns"].items() if ns is not None}
        require(
            times.keys() == phase_names
            and all(type(ns) is int and ns >= 0 for ns in times.values())
            and sum(times.values()) <= int(sample["check_ns"]),
            "timings disagree with the phases that ran",
        )


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("probe", type=Path)
    parser.add_argument("revision")
    args = parser.parse_args()
    cli, probe = args.cli.resolve(strict=True), args.probe.resolve(strict=True)
    cli_sha, probe_sha = digest(cli), digest(probe)
    cases = {case.name: case for case in BENCH["CASES"]}
    for name in CASES:
        case = cases[name]
        source = BENCH["ROOT"] / case.source
        source_sha = digest(source)
        explicit = subprocess.run(
            [
                cli,
                "check",
                source,
                "--scenario",
                case.scenario,
                "--property",
                case.property,
                "--solver",
                "owned",
                "--work-limit",
                str(LIMIT),
                "--json-v2",
            ],
            capture_output=True,
            timeout=30,
            check=False,
        )
        report = json.loads(explicit.stdout)
        verdict, selected = BENCH["verify"](
            report,
            args.revision,
            case,
            source_sha,
            "owned",
            LIMIT,
            explicit.returncode,
        )
        require(
            (verdict, selected) == (case.verdict, "owned"),
            "ordinary verified check did not complete",
        )
        profile = json.loads(
            subprocess.check_output(
                [
                    probe,
                    source,
                    case.scenario,
                    case.property,
                    "profile-verified",
                    str(LIMIT),
                    str(REPEATS),
                ],
                timeout=90,
            )
        )
        require(
            profile["schema"] == "model-workbench/verified-structural-phase-profile/v1"
            and profile["revision"] == args.revision
            and profile["source_sha256"] == source_sha == digest(source)
            and (profile["scenario"], profile["property"], profile["work_limit"])
            == (case.scenario, case.property, str(LIMIT)),
            "the profile identifies a different request",
        )
        verify(profile, report["result"])
        print(
            json.dumps(
                {
                    "case": name,
                    "cli_sha256": cli_sha,
                    "probe_sha256": probe_sha,
                    "reference": report,
                    "reference_exit": explicit.returncode,
                    **profile,
                }
            ),
            flush=True,
        )
    require(digest(cli) == cli_sha and digest(probe) == probe_sha, "an executable changed")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Plan or execute an exact-binary, interleaved Auto/Generic benchmark matrix.

Default mode prints the plan. Execution requires --execute and an exact binary
SHA256. Each lab run retains its own identity, timing samples and fresh-child
RSS measurements. Combined Auto/Generic results cannot qualify individual
storage classes without the corresponding isolated cohort evidence.
Use --repeat and --heavy-repeat to configure repetitions without changing cases.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import statistics
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, NotRequired, TypedDict

ROOT = Path(__file__).resolve().parent.parent
HEAVY = {"packages4-structural", "packages4-representatives"}
type LabReport = dict[str, Any]


@dataclass(frozen=True)
class Case:
    group: int
    workload: str
    storage: str
    repeat: int

    @property
    def filename(self) -> str:
        return f"g{self.group}-{self.workload}-{self.storage}.json"


def plan(
    workloads: list[str],
    heavy: set[str],
    baseline_workloads: set[str] | None = None,
    repeat: int = 10,
    heavy_repeat: int = 3,
) -> list[Case]:
    if not 1 <= repeat <= 1000 or not 1 <= heavy_repeat <= 1000:
        raise ValueError("repeat and heavy-repeat must be 1..1000")
    cases = []
    for group in range(3):
        for position, workload in enumerate(workloads):
            modes = ["generic", "auto"]
            if baseline_workloads is not None and workload in baseline_workloads:
                modes.insert(0, "baseline")
            rotation = (group + position) % len(modes)
            modes = modes[rotation:] + modes[:rotation]
            cases.extend(
                Case(group, workload, mode, heavy_repeat if workload in heavy else repeat)
                for mode in modes
            )
    return cases


def repeat_count(value: str) -> int:
    try:
        count = int(value)
    except ValueError as error:
        raise argparse.ArgumentTypeError("repeat count must be an integer in 1..1000") from error
    if not 1 <= count <= 1000:
        raise argparse.ArgumentTypeError("repeat count must be 1..1000")
    return count


def digest(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def command_json(command: list[str], timeout: int = 60) -> LabReport:
    completed = subprocess.run(
        command, cwd=ROOT, capture_output=True, text=True, check=True, timeout=timeout
    )
    value = json.loads(completed.stdout)
    if not isinstance(value, dict):
        raise TypeError("command did not emit a JSON object")
    return value


def semantics(report: LabReport) -> tuple[object, object, object]:
    sample = report["prepared_document_sample"]
    return sample["verdict"], sample["semantic"], sample.get("replay")


class Metrics(TypedDict):
    group_medians_ms: list[float]
    median_ms: float
    fresh_rss_bytes: list[int]
    median_fresh_rss_bytes: float
    max_fresh_rss_bytes: int


class MatrixRow(TypedDict):
    workload: str
    modes: dict[str, Metrics]
    latency_improvement_fraction: float
    max_fresh_rss_ratio: float
    generic_to_baseline_latency_ratio: NotRequired[float]
    auto_to_baseline_latency_ratio: NotRequired[float]


class MatrixSummary(TypedDict):
    measurement: str
    individual_class_promotion_established: bool
    limitations: str
    rows: list[MatrixRow]


def summarize(reports: dict[Case, LabReport]) -> MatrixSummary:
    rows: list[MatrixRow] = []
    for workload in dict.fromkeys(case.workload for case in reports):
        modes: dict[str, Metrics] = {}
        reference = None
        available_modes = (
            ("baseline", "generic", "auto")
            if any(c.workload == workload and c.storage == "baseline" for c in reports)
            else ("generic", "auto")
        )
        for mode in available_modes:
            samples = [
                report
                for case, report in reports.items()
                if case.workload == workload and case.storage == mode
            ]
            for report in samples:
                if reference is not None and semantics(report) != reference:
                    raise ValueError(f"semantic mismatch for {workload}/{mode}")
                reference = semantics(report)
            times = [report["prepared_document_sample"]["median_ms"] for report in samples]
            rss = [
                int(sample["peak_rss_bytes"])
                for report in samples
                for sample in report["fresh_process_samples"]
            ]
            modes[mode] = {
                "group_medians_ms": times,
                "median_ms": statistics.median(times),
                "fresh_rss_bytes": rss,
                "median_fresh_rss_bytes": statistics.median(rss),
                "max_fresh_rss_bytes": max(rss),
            }
        generic, auto = modes["generic"], modes["auto"]
        row: MatrixRow = {
            "workload": workload,
            "modes": modes,
            "latency_improvement_fraction": 1 - auto["median_ms"] / generic["median_ms"],
            "max_fresh_rss_ratio": auto["max_fresh_rss_bytes"] / generic["max_fresh_rss_bytes"],
        }
        if "baseline" in modes:
            reference_median = modes["baseline"]["median_ms"]
            row["generic_to_baseline_latency_ratio"] = generic["median_ms"] / reference_median
            row["auto_to_baseline_latency_ratio"] = auto["median_ms"] / reference_median
        rows.append(row)
    return {
        "measurement": "combined_auto_generic_matrix",
        "individual_class_promotion_established": False,
        "limitations": "Requires separate class attribution, allocation traffic, browser queries and frozen baseline controls; RSS includes preparation, not only collections.",
        "rows": rows,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--binary-sha256")
    parser.add_argument("--baseline-binary", type=Path)
    parser.add_argument("--baseline-binary-sha256")
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--workloads", nargs="+")
    parser.add_argument("--heavy", nargs="*", default=sorted(HEAVY))
    parser.add_argument("--repeat", type=repeat_count, default=10)
    parser.add_argument("--heavy-repeat", type=repeat_count, default=3)
    parser.add_argument("--rss-samples", type=int, default=3)
    parser.add_argument("--timeout", type=int, default=3600)
    parser.add_argument("--execute", action="store_true")
    args = parser.parse_args()
    binary = args.binary.resolve()
    actual_digest = digest(binary)
    if args.execute and args.binary_sha256 != actual_digest:
        parser.error("--execute requires --binary-sha256 matching the frozen binary")
    if not 1 <= args.rss_samples <= 100 or not 1 <= args.timeout <= 86400:
        parser.error("rss-samples must be1..100 and timeout1..86400 seconds")
    available = command_json([str(binary), "list"])["workloads"]
    workloads = args.workloads or available
    if len(set(workloads)) != len(workloads) or any(w not in available for w in workloads):
        parser.error("workloads must be distinct supported lab IDs")
    baseline = args.baseline_binary.resolve() if args.baseline_binary else None
    baseline_digest = digest(baseline) if baseline else None
    if args.execute and baseline and args.baseline_binary_sha256 != baseline_digest:
        parser.error("baseline SHA256 must match frozen baseline binary")
    baseline_workloads = (
        set(command_json([str(baseline), "list"])["workloads"]) if baseline else None
    )
    cases = plan(workloads, set(args.heavy), baseline_workloads, args.repeat, args.heavy_repeat)
    manifest = {
        "schema_version": 1,
        "binary": str(binary),
        "binary_sha256": actual_digest,
        "baseline_binary": str(baseline) if baseline else None,
        "baseline_binary_sha256": baseline_digest,
        "planner_sha256": digest(Path(__file__)),
        "identity": command_json([str(binary), "identity"]),
        "rss_samples_per_case": args.rss_samples,
        "cases": [asdict(case) for case in cases],
        "status": "planned",
    }
    if not args.execute:
        print(json.dumps(manifest, indent=2))
        return
    args.out.mkdir(parents=True, exist_ok=False)
    manifest_path = args.out / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
    reports: dict[Case, LabReport] = {}
    try:
        for index, case in enumerate(cases):
            executable = baseline if case.storage == "baseline" else binary
            expected_digest = baseline_digest if case.storage == "baseline" else actual_digest
            if executable is None or digest(executable) != expected_digest:
                raise ValueError("frozen binary changed during matrix")
            print(f"[{index + 1}/{len(cases)}] {case.filename}", flush=True)
            command = [
                str(executable),
                "run",
                case.workload,
                "--repeat",
                str(case.repeat),
                "--rss-samples",
                str(args.rss_samples),
                "--out",
                str((args.out / case.filename).resolve()),
            ]
            if case.storage != "baseline":
                command.extend(["--storage", case.storage])
            report = command_json(command, args.timeout)
            if report["identity"]["binary_sha256"] != expected_digest:
                raise ValueError("lab report binary identity mismatch")
            reports[case] = report
        summary = summarize(reports)
        (args.out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
        manifest["status"] = "complete"
    except (OSError, TypeError, ValueError, subprocess.SubprocessError) as error:
        manifest["status"] = "failed"
        manifest["error"] = str(error)
        raise
    finally:
        manifest["completed_cases"] = len(reports)
        manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    main()

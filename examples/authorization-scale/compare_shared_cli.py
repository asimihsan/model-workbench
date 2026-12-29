# SPDX-License-Identifier: MPL-2.0
"""Compare ordinary and shared batch checks through the native Workbench CLI."""

import argparse
import hashlib
import json
import os
import re
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path

from compare_projection import summary
from compare_safety_batch import PROPERTIES, decimal, sha256, source_for_scope
from generate import LEVELS
from measure_process import Measurement, run_process
from repaired_counts import repaired_counts

ROOT = Path(__file__).resolve().parents[2]
INBOX = "examples/durable-inbox/durable_inbox.model"
WORK_LIMIT = 500_000_000
WALL_SECONDS = 60
RSS_KIB = 768 * 1024
ARMS = ("isolated", "shared")


@dataclass(frozen=True)
class Case:
    source: str
    scenario: str
    properties: tuple[str, ...]
    graph: tuple[int, int]
    pairs: int


def cases() -> dict[str, Case]:
    small = source_for_scope("small")
    small_graph = repaired_counts(LEVELS["small"])
    return {
        "tiny-triple": Case(source_for_scope("tiny"), "Repaired", PROPERTIES, (93, 144), 6),
        "small-single": Case(small, "Repaired", PROPERTIES[:1], small_graph, 3),
        "small-pair": Case(small, "Repaired", PROPERTIES[:2], small_graph, 3),
        "small-triple": Case(small, "Repaired", PROPERTIES, small_graph, 3),
        "inbox-triple": Case(
            (ROOT / INBOX).read_text(encoding="utf-8"),
            "Safe",
            ("AtMostOnce", "AckedEffect", "Defined"),
            (60, 176),
            6,
        ),
    }


def ordered_arms(pair: int) -> tuple[str, str]:
    return ARMS if pair % 2 == 0 else ARMS[::-1]


def validate_report(report: object, case: Case, revision: str, source: str) -> list[int]:
    if (
        not isinstance(report, dict)
        or report.get("schema") != "model-workbench/check-selection/v1"
        or report.get("diagnostic") is not None
        or report["engine"]["revision"] != revision
        or report["source_sha256"] != source
    ):
        raise ValueError("Shared CLI report has the wrong schema, revision or source")
    request = report["request"]
    if (
        request["solver"] != "exhaustive"
        or request["work_limit_scope"] != "per_query"
        or decimal(request["work_limit"]) != WORK_LIMIT
        or request["selection"]["filters"]
        != {"scenarios": [case.scenario], "properties": list(case.properties)}
        or decimal(request["selection"]["missing_combinations"]) != 0
    ):
        raise ValueError("Shared CLI report used different filters, solver or work allowance")
    rows = report["rows"]
    if [(row["query"]["scenario"], row["query"]["property"]) for row in rows] != [
        (case.scenario, name) for name in case.properties
    ]:
        raise ValueError("Shared CLI report is missing source-ordered queries")
    totals = report["totals"]
    if (
        decimal(totals["queries"]) != len(case.properties)
        or decimal(totals["completed"]) != len(case.properties)
        or decimal(totals["passed"]) != len(case.properties)
        or any(
            decimal(totals[key])
            for key in ("failed", "cutoffs", "diagnostics", "no_admissible_configuration")
        )
    ):
        raise ValueError("Shared CLI report did not complete all checks")
    logical_work = []
    for row in rows:
        if row["status"] != "checked":
            raise ValueError("Shared CLI report contains an unchecked row")
        result = row["result"]
        evidence = result["evidence"]
        if (
            result["source_sha256"] != source
            or result["selection"]["scenario"] != case.scenario
            or result["selection"]["property"] != row["query"]["property"]
            or result["verdict"] != "holds"
            or result["solver"]["selected"] != "exhaustive"
            or decimal(result["work_limit"]) != WORK_LIMIT
            or evidence["kind"] != "exhaustive"
            or evidence["coverage"] != "labeled"
            or evidence["witness"] is not None
            or evidence["lasso"] is not None
        ):
            raise ValueError(
                "Shared CLI report does not establish the expected labeled safety result"
            )
        stats = evidence["stats"]
        work = decimal(stats["work"])
        if (
            not 0 < work <= WORK_LIMIT
            or (decimal(stats["states"]), decimal(stats["named_edges"])) != case.graph
        ):
            raise ValueError(
                "Shared CLI work or graph counters differ from the independent control"
            )
        logical_work.append(work)
    return logical_work


def summarize(rows: list[Measurement]) -> dict[str, float | int | None]:
    headline: dict[str, float | int | None] = dict(summary(rows))
    headline["wait4_peak_rss_upper_bound_kib"] = headline.pop("peak_rss_kib")
    peaks = [row.sampled_child_peak_kib for row in rows if row.sampled_child_peak_kib is not None]
    headline["sampled_child_peak_kib"] = max(peaks, default=None)
    headline["sampled_child_peak_trials"] = len(peaks)
    return headline


def run_case(
    binary: Path, revision: str, directory: Path, case: Case
) -> dict[str, dict[str, float | int | None]]:
    directory.mkdir()
    source = directory / "workload.model"
    source.write_text(case.source, encoding="utf-8")
    source_digest = sha256(source)
    common = [
        str(binary),
        "check",
        str(source),
        "--all",
        "--json",
        "--solver",
        "exhaustive",
        "--scenario",
        case.scenario,
        "--work-limit",
        str(WORK_LIMIT),
    ]
    for property_name in case.properties:
        common.extend(("--property", property_name))
    samples: dict[str, list[Measurement]] = {arm: [] for arm in ARMS}
    reference: tuple[bytes, bytes] | None = None
    with (directory / "trials.jsonl").open("x", encoding="utf-8") as index:
        for pair in range(case.pairs):
            for arm in ordered_arms(pair):
                command = [*common, "--share-safety"] if arm == "shared" else common
                stem = f"{pair:03d}-{arm}"
                stdout, stderr = directory / f"{stem}.json", directory / f"{stem}.stderr"
                measured = run_process(command, directory, stdout, stderr, WALL_SECONDS, RSS_KIB)
                row = {
                    "pair": pair,
                    "arm": arm,
                    "stdout": stdout.name,
                    "stderr": stderr.name,
                    "measurement": asdict(measured),
                }
                try:
                    if measured.limit is not None or measured.exit_code != 0:
                        raise RuntimeError(f"{directory.name}/{stem} did not complete")
                    observed = stdout.read_bytes(), stderr.read_bytes()
                    logical_work = validate_report(
                        json.loads(observed[0]), case, revision, source_digest
                    )
                    if reference is not None and observed != reference:
                        raise ValueError(f"{directory.name}/{stem} changed the ordinary CLI report")
                except OSError, ValueError, KeyError, TypeError, RuntimeError:
                    index.write(json.dumps(row) + "\n")
                    raise
                reference = observed
                index.write(json.dumps(row | {"logical_work": logical_work}) + "\n")
                samples[arm].append(measured)
    return {arm: summarize(rows) for arm, rows in samples.items()}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    revision = args.revision
    if re.fullmatch(r"[a-f0-9]{40}", revision) is None:
        parser.error("expected an exact Workbench revision")
    binary = args.binary.resolve(strict=True)
    version = subprocess.check_output([binary, "--version"], text=True, timeout=10).strip()
    if not version.endswith(f"(revision {revision})"):
        raise ValueError("Shared CLI benchmark requires the exact revision-stamped build")
    binary_digest = sha256(binary)
    cpu = min(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {cpu})
    output = args.output.resolve()
    output.mkdir()
    workload = cases()
    (output / "campaign.json").write_text(
        json.dumps(
            {
                "revision": revision,
                "version": version,
                "binary_sha256": binary_digest,
                "cpu": cpu,
                "work_limit": str(WORK_LIMIT),
                "wall_seconds": WALL_SECONDS,
                "rss_kib": RSS_KIB,
                "cases": {
                    name: {
                        "source_sha256": hashlib.sha256(case.source.encode()).hexdigest(),
                        "scenario": case.scenario,
                        "properties": case.properties,
                        "graph": case.graph,
                        "pairs": case.pairs,
                    }
                    for name, case in workload.items()
                },
            },
            indent=2,
        )
        + "\n"
    )
    results = {
        name: run_case(binary, revision, output / name, case) for name, case in workload.items()
    }
    if sha256(binary) != binary_digest:
        raise ValueError("The shared CLI benchmark binary changed during measurement")
    (output / "summary.json").write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()

# SPDX-License-Identifier: MPL-2.0
"""Measure native safeguard checking while requiring identical charged evidence."""

import argparse
import json
import os
import re
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import TypedDict, cast

from compare_parallel_cli import cpu_capacity
from compare_projection import json_object, summary
from compare_safety_batch import decimal, sha256
from generate import LEVELS, source_for
from measure_process import Measurement, run_process

CAP = 500_000_000
RSS_KIB = 768 * 1024
WALL = 120
ORDERS = ((1, 2, 4), (2, 4, 1), (4, 1, 2))


@dataclass(frozen=True)
class Case:
    name: str
    scope: str
    flags: tuple[str, ...]
    limit: int
    cap: int
    status: int
    expected: tuple[tuple[str, tuple[str, ...], tuple[str, ...]], ...]


SWEEP = (
    "--scenario",
    "Repaired",
    "--scenario",
    "DelegateOnly",
    "--sweep",
    "selfGrant",
    "--value",
    "false",
    "--value",
    "true",
    "--property",
    "AuthorizationSafe",
    "--property",
    "NoUnexpectedAdmin",
)
HOLD = ("holds", "holds")
VIOLATE = ("violation", "violation")
SWEEP_EXPECTED = (
    ("DelegateOnly", ("false",), HOLD),
    ("DelegateOnly", ("true",), VIOLATE),
    ("Repaired", ("false",), HOLD),
    ("Repaired", ("true",), VIOLATE),
)
CASES = (
    Case("sweep", "small", SWEEP, 4_000_000_000, CAP, 1, SWEEP_EXPECTED),
    Case("no-headroom", "tiny", SWEEP, CAP, CAP, 1, SWEEP_EXPECTED),
    Case(
        "subsets",
        "tiny",
        (
            "--scenario",
            "DelegateOnly",
            "--rules",
            "permitOrdinaryGrant,delegatePromotion",
            "--subsets",
            "--property",
            "AuthorizationSafe",
            "--property",
            "NoUnexpectedAdmin",
        ),
        4_000_000_000,
        CAP,
        0,
        tuple(
            ("DelegateOnly", removed, HOLD)
            for removed in (
                (),
                ("delegatePromotion",),
                ("permitOrdinaryGrant",),
                ("delegatePromotion", "permitOrdinaryGrant"),
            )
        ),
    ),
)


class Evidence(TypedDict):
    status: str
    work: str
    model_file: str | None
    trace_file: str | None
    artifact_error: str | None
    trace_sha256: str


class Cell(TypedDict):
    property: str
    status: str
    diagnostic: object
    work: str
    evidence: Evidence


class Boolean(TypedDict):
    kind: str
    value: bool


class Binding(TypedDict):
    name: str
    value: Boolean


class Identity(TypedDict):
    source_sha256: str
    derived_source_sha256: str
    scenario: str
    removed: list[str]
    parameter: Binding


class Row(TypedDict):
    identity: Identity
    cells: list[Cell]


class Report(TypedDict):
    schema: str
    work_limit: str
    cell_work_limit: str
    charged_work: str
    rows: list[Row]


def write_json(path: Path, value: object) -> None:
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def verify_evidence(case: Case, report: Report, directory: Path, source: Path) -> dict[str, str]:
    """Verify finite fixture results and check the work and artifact accounting."""
    uses_subsets = case.name == "subsets"
    version = 3 if uses_subsets else 2
    if (
        report["schema"] != f"model-workbench/rule-sensitivity/v{version}"
        or decimal(report["work_limit"]) != case.limit
        or decimal(report["cell_work_limit"]) != case.cap
        or len(report["rows"]) != len(case.expected)
    ):
        raise ValueError("wrong sensitivity report header")
    digest = sha256(source)
    charged = 0
    retained: dict[str, str] = {}
    for index, (row, (scenario, variant, verdicts)) in enumerate(
        zip(report["rows"], case.expected, strict=True)
    ):
        identity = row["identity"]
        selected = (
            tuple(identity["removed"])
            if uses_subsets
            else (str(identity["parameter"]["value"]["value"]).lower(),)
        )
        if (
            identity["source_sha256"] != digest
            or identity["scenario"] != scenario
            or selected != variant
            or (
                not uses_subsets
                and (
                    identity["parameter"]["name"] != "selfGrant"
                    or identity["parameter"]["value"]["kind"] != "bool"
                    or type(identity["parameter"]["value"]["value"]) is not bool
                )
            )
            or [cell["property"] for cell in row["cells"]]
            != ["AuthorizationSafe", "NoUnexpectedAdmin"]
            or tuple(cell["status"] for cell in row["cells"]) != verdicts
        ):
            raise ValueError("sensitivity row disagrees with the fixture oracle")
        for offset, cell in enumerate(row["cells"]):
            evidence = cell["evidence"]
            work = decimal(cell["work"])
            if work == 0:
                raise ValueError("completed cell reported no search work")
            if cell["status"] == "violation":
                model = f"{index:03d}.model"
                trace = f"{index:03d}-{offset:03d}.trace.json"
                replay = decimal(evidence["work"])
                if (
                    evidence["status"] != "verified"
                    or evidence["model_file"] != model
                    or evidence["trace_file"] != trace
                    or evidence["artifact_error"] is not None
                    or replay == 0
                ):
                    raise ValueError("violation did not publish exact replay evidence")
                for filename, declared in (
                    (model, identity["derived_source_sha256"]),
                    (trace, evidence["trace_sha256"]),
                ):
                    if sha256(directory / filename) != declared:
                        raise ValueError("saved evidence digest does not match the report")
                    retained[filename] = declared
                work += replay
            elif evidence["status"] != "not_applicable":
                raise ValueError("holding cell has unexpected replay evidence")
            if cell["diagnostic"] is not None or not 0 < work <= case.cap:
                raise ValueError("cell had a diagnostic or invalid charged work")
            charged += work
    if charged != decimal(report["charged_work"]) or charged > case.limit:
        raise ValueError("total work disagrees with search and replay charges")
    if {path.name for path in directory.iterdir()} != retained.keys():
        raise ValueError("unexpected evidence files")
    return retained


def run_case(binary: Path, directory: Path, case: Case) -> None:
    directory.mkdir()
    source = directory / "authorization.model"
    source.write_text(source_for(LEVELS[case.scope]), encoding="utf-8")
    previous: tuple[bytes, dict[str, str]] | None = None
    samples: dict[int, list[Measurement]] = {jobs: [] for jobs in ORDERS[0]}
    with (directory / "trials.jsonl").open("x", encoding="utf-8") as index:
        for trial, order in enumerate(ORDERS):
            for jobs in order:
                prefix = f"{trial:02d}-{jobs}"
                stdout, stderr = directory / f"{prefix}.json", directory / f"{prefix}.stderr"
                evidence = directory / prefix
                evidence.mkdir()
                measurement = run_process(
                    [
                        binary,
                        "sensitivity",
                        source,
                        *case.flags,
                        "--jobs",
                        str(jobs),
                        "--work-limit",
                        str(case.limit),
                        "--cell-work-limit",
                        str(case.cap),
                        "--json",
                        "--trace-dir",
                        evidence,
                    ],
                    directory,
                    stdout,
                    stderr,
                    WALL,
                    RSS_KIB,
                )
                index.write(
                    json.dumps(
                        {
                            "trial": trial,
                            "jobs": jobs,
                            "measurement": asdict(measurement),
                        }
                    )
                    + "\n"
                )
                index.flush()
                if measurement.limit is not None or measurement.exit_code != case.status:
                    raise ValueError(
                        f"{case.name}/{prefix} stopped or returned an unexpected status"
                    )
                result = stdout.read_bytes()
                verified = verify_evidence(
                    case, cast(Report, json_object(result)), evidence, source
                )
                observation = result, verified
                if previous is not None and observation != previous:
                    raise ValueError("worker count changed the report or replay evidence")
                previous = observation
                samples[jobs].append(measurement)
    write_json(
        directory / "summary.json", {str(jobs): summary(rows) for jobs, rows in samples.items()}
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if re.fullmatch(r"[0-9a-f]{40}", args.revision) is None:
        parser.error("expected an exact Workbench revision")
    binary = args.binary.resolve(strict=True)
    version = subprocess.check_output([binary, "--version"], text=True, timeout=10).strip()
    if not version.endswith(f"(revision {args.revision})"):
        raise ValueError("sensitivity benchmark requires an exact revision-stamped CLI")
    digest = sha256(binary)
    available, quotas = cpu_capacity()
    if len(available) < 4:
        raise ValueError("the sensitivity benchmark requires four distinct allowed CPU cores")
    cpus = [cpu for cpu, _ in available[:4]]
    os.sched_setaffinity(0, cpus)
    if os.sched_getaffinity(0) != set(cpus):
        raise ValueError("the requested CPU affinity was not applied")
    directory = args.output.resolve()
    directory.mkdir()
    write_json(
        directory / "campaign.json",
        {
            "revision": args.revision,
            "version": version,
            "binary_sha256": digest,
            "cpu_affinity": cpus,
            "thread_sibling_groups": [group for _, group in available[:4]],
            "observed_cpu_quotas": quotas,
            "wall_seconds": WALL,
            "rss_kib": RSS_KIB,
        },
    )
    for case in CASES:
        run_case(binary, directory / case.name, case)
    if sha256(binary) != digest:
        raise ValueError("the benchmark binary changed during measurement")


if __name__ == "__main__":
    main()

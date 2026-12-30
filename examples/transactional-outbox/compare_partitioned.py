# SPDX-License-Identifier: MPL-2.0
"""Measure independent and shared checking of partitioned outbox guarantees."""

import argparse
import hashlib
import json
import os
import subprocess
from dataclasses import asdict
from pathlib import Path
from typing import Any

from generate_partitions import generate, properties
from measure_process import run_process

WORK = 5_000_000
WALL = 10
RSS_KIB = 768 * 1024
ARMS = {
    "ordinary": ("--solver", "exhaustive"),
    "ordinary-shared": ("--solver", "exhaustive", "--share-safety"),
    "reduced": ("--reduce-safety",),
    "reduced-shared": ("--reduce-safety", "--share-safety"),
}


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def verify(report: dict[str, Any], orders: int, arm: str, source: str) -> list[dict[str, Any]]:
    reduced = arm.startswith("reduced")
    request = report["request"]
    require(
        report["schema"]
        == (
            "model-workbench/reduced-safety-batch/v1" if reduced else "model-workbench/check-all/v2"
        )
        and report["source_sha256"] == source
        and report["diagnostic"] is None
        and request["work_limit_scope"] == "per_query"
        and int(request["work_limit"]) == WORK
        and (not reduced or request["share_safety"] == arm.endswith("shared")),
        "batch identity, reduction mode, or work limits differ",
    )
    rows = report["rows"]
    keys = [
        (row["query"]["property"], row["query"]["scenario"], row["query"]["expectation"])
        for row in rows
    ]
    require(
        keys == [(name, "Deployment", "holds") for name in properties(orders)],
        "query inventory differs from the generated scope",
    )
    evidence = []
    for row in rows:
        if reduced:
            result = row["check"]["result"]
            require(
                row["check"]["status"] == "checked" and row["trace"] is None,
                "unexpected reduced row status or trace",
            )
            require(result["verdict"]["kind"] == "holds", "reduced row failed to exhaust")
            counts = int(result["representatives"]), int(result["generated_named_edges"])
            work = int(result["work"]["used"])
        else:
            result = row["result"]
            require(
                row["status"] == "checked" and result["solver"]["selected"] == "exhaustive",
                "unexpected ordinary row status or solver",
            )
            evidence_row = result["evidence"]
            require(
                evidence_row["coverage"] == "labeled" and evidence_row["witness"] is None,
                "unexpected ordinary coverage or witness",
            )
            counts = int(evidence_row["stats"]["states"]), int(evidence_row["stats"]["named_edges"])
            work = int(evidence_row["stats"]["work"])
        verdict = result["verdict"]["kind"] if reduced else result["verdict"]
        # Each local machine has four states and four named edges, including
        # redelivery from Sent. In a representative, other orders stay New.
        expected = (4, 4 * orders) if reduced else (4**orders, orders * 4**orders)
        if verdict == "holds":
            require(
                counts == expected and result["judgement"] == "met",
                "completed graph differs from the product oracle",
            )
        else:
            require(
                not reduced and verdict == "cutoff" and result["judgement"] == "unresolved",
                "unexpected result at the ordinary work boundary",
            )
        require(0 < work <= WORK, "row exceeded its work allowance")
        evidence.append(
            {
                "property": row["query"]["property"],
                "verdict": verdict,
                "counts": counts,
                "work": work,
            }
        )
    holds = sum(row["verdict"] == "holds" for row in evidence)
    require(
        int(report["totals"]["queries"]) == len(evidence)
        and int(report["totals"]["completed"]) == holds
        and int(report["totals"]["passed"]) == holds
        and int(report["totals"]["cutoffs"]) == len(evidence) - holds,
        "aggregate outcome disagrees with its rows",
    )
    return evidence


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workbench", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--orders", type=int, choices=range(1, 11), nargs="+", default=[6, 8, 10])
    parser.add_argument("--repeats", type=int, choices=range(1, 31), default=4)
    parser.add_argument("--revision", help="require this reported engine revision in every batch")
    args = parser.parse_args()
    if len(args.orders) != len(set(args.orders)):
        parser.error("each order count must be listed once")
    binary = args.workbench.resolve()
    output = args.output.resolve()
    output.mkdir()
    binary_sha = digest(binary.read_bytes())
    version = subprocess.check_output([binary, "--version"], text=True, timeout=5).strip()
    manifest = {
        "engine_sha256": binary_sha,
        "reported_version": version,
        "requested_revision": args.revision,
        "orders": args.orders,
        "repeats": args.repeats,
        "work_limit_per_query": WORK,
        "wall_seconds": WALL,
        "rss_kib": RSS_KIB,
        "allowed_cpus": sorted(os.sched_getaffinity(0)),
    }
    (output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    reduced_external_cutoffs = 0
    with (output / "trials.jsonl").open("x", encoding="utf-8") as trials:
        for orders in args.orders:
            source = generate(orders).encode()
            model = output / f"orders-{orders}.model"
            model.write_bytes(source)
            for trial in range(args.repeats):
                # Rotate the starting arm to distribute warmup and drift.
                modes = tuple(ARMS)
                rotate = trial % len(modes)
                rotated = modes[rotate:] + modes[:rotate]
                reports = {}
                for arm in rotated:
                    command = [
                        binary,
                        "check",
                        model,
                        "--all",
                        "--work-limit",
                        str(WORK),
                        "--json",
                        *ARMS[arm],
                    ]
                    stem = f"orders-{orders}-{trial}-{arm}"
                    stdout, stderr = output / f"{stem}.json", output / f"{stem}.stderr"
                    result = run_process(command, output, stdout, stderr, WALL, RSS_KIB)
                    row = {
                        "orders": orders,
                        "trial": trial,
                        "arm": arm,
                        "command": [str(argument) for argument in command],
                        "measurement": asdict(result),
                    }
                    if result.limit is not None:
                        if arm.startswith("reduced"):
                            reduced_external_cutoffs += 1
                        trials.write(json.dumps(row) + "\n")
                        continue
                    report = json.loads(stdout.read_bytes())
                    require(
                        args.revision is None or report["engine"]["revision"] == args.revision,
                        "wrong engine revision",
                    )
                    rows = verify(report, orders, arm, digest(source))
                    has_cutoff = any(check["verdict"] == "cutoff" for check in rows)
                    require(
                        result.exit_code == (3 if has_cutoff else 0),
                        "process status disagrees with its report",
                    )
                    reports[arm] = rows
                    trials.write(json.dumps({**row, "checks": rows}) + "\n")
                for mode in ("ordinary", "reduced"):
                    shared = f"{mode}-shared"
                    if mode in reports and shared in reports:
                        require(reports[mode] == reports[shared], f"sharing changed a {mode} row")
                trials.flush()
    require(
        digest(binary.read_bytes()) == binary_sha, "benchmark executable changed during the run"
    )
    require(
        reduced_external_cutoffs == 0,
        f"{reduced_external_cutoffs} reduced trials reached external limits; see trials.jsonl",
    )


if __name__ == "__main__":
    main()

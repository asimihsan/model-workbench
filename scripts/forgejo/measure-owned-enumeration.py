"""Compare bounded SAT-order batches with labeled Flexible Paxos pages."""

from __future__ import annotations

import argparse
import hashlib
import json
import resource
import statistics
import subprocess
import sys
import tempfile
import time
from itertools import product
from pathlib import Path
from runpy import run_path
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from structural_benchmark_records import EnumerationEffort, EnumerationSample, MetricName

PAXOS = run_path(str(Path(__file__).with_name("compare-flexible-paxos.py")))
SOURCE = PAXOS["SOURCE"]
BUDGETS = {"ordinary": PAXOS["ORDINARY_LIMIT"], "owned": 20_000_000}
SCENARIO = "Safe"
QUERY = "SingleFailureAvailable"


def require(condition: object, message: str) -> None:
    if not condition:
        raise ValueError(message)


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def sample(
    binary: Path, revision: str, mode: str, limit: int, work: int, after: Path | None = None
) -> EnumerationSample:
    if mode == "ordinary":
        args = [
            binary,
            "enumerate",
            SOURCE,
            "--scenario",
            SCENARIO,
            "--property",
            QUERY,
            "--limit",
            str(limit),
            "--work-limit",
            str(work),
        ]
        if after is not None:
            args.extend(["--after", after])
    else:
        require(after is None, "SAT order does not take an ordinary enumeration cursor")
        args = [binary, SOURCE, SCENARIO, QUERY, "enumerate-owned-study", str(work), str(limit)]
    started = time.monotonic()
    result = subprocess.run(args, capture_output=True, timeout=180, check=False)
    wall = time.monotonic() - started
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    report = json.loads(result.stdout)
    require(
        (report["scenario"], report["property"]) == (SCENARIO, QUERY)
        and result.returncode == (3 if mode == "ordinary" and report["status"] == "cutoff" else 0),
        "result identifies an unexpected query or termination",
    )
    effort: EnumerationEffort = {}
    if mode == "ordinary":
        require(
            report["schema"] == "model-workbench/enumeration/v1"
            and report["coverage"] == "labeled",
            "unexpected ordinary enumeration format",
        )
        artifacts = [file["artifact"] for file in report["configurations"]]
        work_used = {"ordinary_work": int(report["work"])}
    else:
        require(
            report["schema"] == "model-workbench/owned-enumeration-study/v1"
            and report["source_sha256"] == digest(SOURCE)
            and report["revision"] == revision
            and report["work_limit"] == str(work),
            "unexpected probe or source identity",
        )
        artifacts = report["configurations"]
        work_used = {field: report[field] for field in ("search_work", "verification_work")}
        solves, blockers = (report[key] for key in ("solves", "blocking_literals"))
        require(
            type(solves) is int
            and 0 <= solves <= limit + 2
            and type(blockers) is int
            and 0 <= blockers <= 16 * len(artifacts),
            "solver exceeded the batch request or blocking bound",
        )
        if report["status"] in {"more", "exhausted"}:
            require(
                solves == len(artifacts) + 1 and blockers == len(artifacts) * 16,
                "completed owned batch did not block all projected memberships and look ahead",
            )
        effort = {"solves": solves, "blocking_literals": blockers}
    require(
        all(type(amount) is int and amount >= 0 for amount in work_used.values())
        and sum(work_used.values()) <= work,
        "reported work exceeds the batch allowance",
    )
    require(len(artifacts) <= limit, "too many configurations")
    decoded = []
    source_sha = digest(SOURCE)
    for artifact in artifacts:
        payload = artifact["payload"]
        require(
            artifact["version"] == 1
            and payload["source_sha256"] == source_sha
            and payload["model"] == "FlexibleQuorums"
            and payload["origin_scenario"] == SCENARIO,
            "configuration artifact has a different origin",
        )
        masks = PAXOS["decode_design"](payload["instance"], SCENARIO)
        require(PAXOS["matches"](masks, QUERY), "configuration is not available after one failure")
        decoded.append(masks)
    require(
        len({tuple(masks) for masks in decoded}) == len(decoded), "duplicate labeled configurations"
    )
    return {
        "mode": mode,
        "status": report["status"],
        **effort,
        "work": work_used,
        "work_limit": work,
        "masks": decoded,
        "last": artifacts[-1] if artifacts else None,
        "wall_seconds": wall,
        "cpu_seconds": usage.ru_utime + usage.ru_stime,
        "child_high_water_rss_kib": usage.ru_maxrss,
    }


def compare(cli: Path, probe: Path, revision: str, trials: int) -> None:
    source_sha = digest(SOURCE)
    binaries = {"ordinary": cli, "owned": probe}
    signatures = {name: digest(binary) for name, binary in binaries.items()}
    oracle = set()
    for masks in product(range(16), repeat=4):
        if all(PAXOS["classification"](masks)):
            oracle.add(masks)
    require(len(oracle) == 24, "the bounded quorum oracle changed")
    ordinary_check = PAXOS["measure"](cli, revision, PAXOS["ROBUST"], "ordinary", 20_000_000)
    require(
        (ordinary_check["exit_code"], ordinary_check["verdict"]) == (0, "instance-found"),
        "ordinary CLI baseline changed",
    )

    def invoke(
        mode: str, limit: int, work: int | None = None, after: Path | None = None
    ) -> EnumerationSample:
        command = [
            sys.executable,
            "-I",
            "-B",
            __file__,
            cli,
            probe,
            revision,
            "--sample",
            mode,
            str(limit),
            str(BUDGETS[mode] if work is None else work),
        ]
        if after is not None:
            command.extend(["--after", after])
        return json.loads(subprocess.check_output(command, timeout=190))

    # The ordinary cursor is valid only for the ordinary source-bound page order.
    with tempfile.TemporaryDirectory(prefix="quorum-pages-") as path:
        cursor = Path(path) / "after.json"
        seen = set()
        for page in range(3):
            row = invoke("ordinary", 8, after=None if page == 0 else cursor)
            choices = {tuple(masks) for masks in row["masks"]}
            require(
                len(choices) == 8
                and seen.isdisjoint(choices)
                and row["status"] == ("exhausted" if page == 2 else "more"),
                "ordinary cursor repeated a choice or ended unexpectedly",
            )
            seen.update(choices)
            cursor.write_text(json.dumps(row["last"]), encoding="utf-8")
            print(json.dumps({"ordinary_page": page, **row}), flush=True)
        require(seen == oracle, "ordinary pages disagree with the exact oracle")
    partial = invoke("owned", 8)
    require(
        partial["status"] == "more"
        and len(partial["masks"]) == 8
        and {tuple(masks) for masks in partial["masks"]} <= oracle,
        "owned prefix disagrees with the exact oracle",
    )
    cutoff = invoke("owned", 8, 1)
    require(cutoff["status"] == "cutoff" and not cutoff["masks"], "owned cutoff certified a result")
    print(json.dumps({"owned_prefix": partial, "cutoff": cutoff}), flush=True)

    rows: dict[str, list[EnumerationSample]] = {mode: [] for mode in binaries}
    for trial in range(trials):
        for mode in binaries if trial % 2 == 0 else reversed(binaries):
            row = invoke(mode, 24)
            require(
                row["status"] == "exhausted" and {tuple(masks) for masks in row["masks"]} == oracle,
                "completed batch disagrees with the exact labeled set",
            )
            rows[mode].append(row)
            print(json.dumps({"trial": trial, **row}), flush=True)
    require(
        source_sha == digest(SOURCE)
        and signatures == {name: digest(binary) for name, binary in binaries.items()},
        "source or executable changed during the experiment",
    )
    metrics: tuple[MetricName, ...] = ("wall_seconds", "cpu_seconds", "child_high_water_rss_kib")
    print(
        json.dumps(
            {
                "revision": revision,
                "source_sha256": source_sha,
                "binary_sha256": signatures,
                "matches": len(oracle),
                "trials_per_mode": trials,
                "medians": {
                    mode: {
                        metric: statistics.median(row[metric] for row in samples)
                        for metric in metrics
                    }
                    for mode, samples in rows.items()
                },
            }
        ),
        flush=True,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("probe", type=Path)
    parser.add_argument("revision")
    parser.add_argument("--trials", type=int, default=12, choices=range(1, 31))
    parser.add_argument("--sample", nargs=3, metavar=("MODE", "LIMIT", "WORK"))
    parser.add_argument("--after", type=Path)
    args = parser.parse_args()
    cli, probe = args.cli.resolve(strict=True), args.probe.resolve(strict=True)
    if args.sample:
        mode, limit, work = args.sample
        binary = {"ordinary": cli, "owned": probe}[mode]
        print(json.dumps(sample(binary, args.revision, mode, int(limit), int(work), args.after)))
    else:
        compare(cli, probe, args.revision, args.trials)

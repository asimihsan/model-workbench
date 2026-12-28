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
BUDGETS = {"ordinary": PAXOS["ORDINARY_LIMIT"], "owned": 20_000_000, "owned-page": 20_000_000}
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
        args = [binary, SOURCE, SCENARIO, QUERY, "enumerate-owned-study", str(work), str(limit)]
        if mode == "owned-page":
            args.append(after if after is not None else "-")
        else:
            require(after is None, "single-batch SAT order does not take a cursor")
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
        schema = (
            "model-workbench/owned-enumeration-page-study/v2"
            if mode == "owned-page"
            else "model-workbench/owned-enumeration-study/v2"
        )
        require(
            report["schema"] == schema
            and report["source_sha256"] == digest(SOURCE)
            and report["revision"] == revision
            and report["work_limit"] == str(work),
            "unexpected probe or source identity",
        )
        artifacts = report["configurations"]
        work_used = {
            field: report[field] for field in ("search_work", "verification_work", "proof_work")
        }
        resume = 0
        if mode == "owned-page" and after is not None:
            resume = json.loads(after.read_bytes())["position"]
        solves, blockers = (report[key] for key in ("solves", "blocking_literals"))
        require(
            type(solves) is int
            and 0 <= solves <= resume + limit + 2
            and type(blockers) is int
            and 0 <= blockers <= 16 * (resume + len(artifacts)),
            "solver exceeded the batch request or blocking bound",
        )
        if report["status"] in {"more", "exhausted"}:
            require(
                solves == resume + len(artifacts) + 1
                and blockers == (resume + len(artifacts)) * 16,
                "completed owned batch did not block all projected memberships and look ahead",
            )
        if report["status"] in {"more", "exhausted"}:
            require(
                (work_used["proof_work"] > 0) == (report["status"] == "exhausted"),
                "completed batch has inconsistent contradiction-checking work",
            )
        effort = {"solves": solves, "blocking_literals": blockers}
        if mode == "owned-page":
            prefix = report["prefix_work"]
            cursor = report["next_cursor"]
            require(
                type(prefix) is int
                and 0 <= prefix <= sum(work_used.values())
                and (prefix > 0) == (resume > 0)
                and (
                    (
                        report["status"] == "more"
                        and isinstance(cursor, dict)
                        and cursor["position"] == resume + len(artifacts)
                    )
                    or (report["status"] == "exhausted" and cursor is None)
                ),
                "unexpected prefix work or cursor position",
            )
            effort.update(prefix_work=prefix, next_cursor=cursor)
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


def invoke(
    cli: Path,
    probe: Path,
    revision: str,
    mode: str,
    limit: int,
    work: int | None = None,
    after: Path | None = None,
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


def exact_oracle() -> set[tuple[int, ...]]:
    oracle = {
        masks for masks in product(range(16), repeat=4) if all(PAXOS["classification"](masks))
    }
    require(len(oracle) == 24, "the bounded quorum oracle changed")
    return oracle


def compare(cli: Path, probe: Path, revision: str, trials: int) -> None:
    source_sha = digest(SOURCE)
    binaries = {"ordinary": cli, "owned": probe}
    signatures = {name: digest(binary) for name, binary in binaries.items()}
    oracle = exact_oracle()
    ordinary_check = PAXOS["measure"](cli, revision, PAXOS["ROBUST"], "ordinary", 20_000_000)
    require(
        (ordinary_check["exit_code"], ordinary_check["verdict"]) == (0, "instance-found"),
        "ordinary CLI baseline changed",
    )

    # The ordinary cursor is valid only for the ordinary source-bound page order.
    with tempfile.TemporaryDirectory(prefix="quorum-pages-") as path:
        cursor = Path(path) / "after.json"
        seen = set()
        for page in range(3):
            row = invoke(cli, probe, revision, "ordinary", 8, after=None if page == 0 else cursor)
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
    partial = invoke(cli, probe, revision, "owned", 8)
    require(
        partial["status"] == "more"
        and len(partial["masks"]) == 8
        and {tuple(masks) for masks in partial["masks"]} <= oracle,
        "owned prefix disagrees with the exact oracle",
    )
    cutoff = invoke(cli, probe, revision, "owned", 8, 1)
    require(cutoff["status"] == "cutoff" and not cutoff["masks"], "owned cutoff certified a result")
    print(json.dumps({"owned_prefix": partial, "cutoff": cutoff}), flush=True)

    rows: dict[str, list[EnumerationSample]] = {mode: [] for mode in binaries}
    for trial in range(trials):
        for mode in binaries if trial % 2 == 0 else reversed(binaries):
            row = invoke(cli, probe, revision, mode, 24)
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


def compare_pages(cli: Path, probe: Path, revision: str, trials: int) -> None:
    source_sha, probe_sha = digest(SOURCE), digest(probe)
    oracle = exact_oracle()
    sizes = (24, 4, 7, 12)
    totals: dict[int, list[dict[str, int | float]]] = {size: [] for size in sizes}
    reference: list[list[int]] | None = None
    one_batch_work: int | None = None

    with tempfile.TemporaryDirectory(prefix="owned-quorum-pages-") as directory:
        cursor_path = Path(directory) / "after.json"
        for trial in range(trials):
            rotation = trial % len(sizes)
            for size in sizes[rotation:] + sizes[:rotation]:
                pages: list[EnumerationSample] = []
                after = None
                mode = "owned" if size == 24 else "owned-page"
                for offset in range(0, len(oracle), size):
                    row = invoke(cli, probe, revision, mode, size, after=after)
                    pages.append(row)
                    final = offset + size >= len(oracle)
                    require(
                        len(row["masks"]) == min(size, len(oracle) - offset)
                        and row["status"] == ("exhausted" if final else "more"),
                        "owned page ended early or returned the wrong number of results",
                    )
                    if not final:
                        cursor_path.write_text(json.dumps(row["next_cursor"]), encoding="utf-8")
                        after = cursor_path
                    print(
                        json.dumps({"trial": trial, "page_size": size, "offset": offset, **row}),
                        flush=True,
                    )
                masks = [masks for row in pages for masks in row["masks"]]
                require(
                    {tuple(masks) for masks in masks} == oracle, "paged result differs from oracle"
                )
                if reference is None:
                    reference = masks
                require(masks == reference, "paged order differs from the uninterrupted SAT order")
                final_work = sum(pages[-1]["work"].values())
                if one_batch_work is None:
                    one_batch_work = final_work
                require(
                    final_work == one_batch_work, "last page did not reconstruct the full search"
                )
                totals[size].append(
                    {
                        "wall_seconds": sum(row["wall_seconds"] for row in pages),
                        "cpu_seconds": sum(row["cpu_seconds"] for row in pages),
                        "peak_page_rss_kib": max(row["child_high_water_rss_kib"] for row in pages),
                        "work": sum(sum(row["work"].values()) for row in pages),
                        "prefix_work": sum(row.get("prefix_work", 0) for row in pages),
                    }
                )
    require(
        source_sha == digest(SOURCE) and probe_sha == digest(probe),
        "source or executable changed during the paging comparison",
    )
    print(
        json.dumps(
            {
                "revision": revision,
                "source_sha256": source_sha,
                "probe_sha256": probe_sha,
                "matches": len(oracle),
                "trials_per_size": trials,
                "medians": {
                    size: {
                        key: statistics.median(row[key] for row in measurements)
                        for key in measurements[0]
                    }
                    for size, measurements in totals.items()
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
    parser.add_argument("--compare-pages", action="store_true")
    args = parser.parse_args()
    cli, probe = args.cli.resolve(strict=True), args.probe.resolve(strict=True)
    if args.sample:
        mode, limit, work = args.sample
        binary = {"ordinary": cli, "owned": probe, "owned-page": probe}[mode]
        print(json.dumps(sample(binary, args.revision, mode, int(limit), int(work), args.after)))
    elif args.compare_pages:
        compare_pages(cli, probe, args.revision, args.trials)
    else:
        compare(cli, probe, args.revision, args.trials)

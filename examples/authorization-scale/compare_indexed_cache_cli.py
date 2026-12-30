# SPDX-License-Identifier: MPL-2.0
"""Measure whole-process memory while several certified indexed queries run."""

import argparse
import json
import os
import re
import subprocess
from dataclasses import asdict
from pathlib import Path
from statistics import median
from typing import Any

from compare_parallel_cli import RowArrival, balanced_order, cpu_capacity
from compare_safety_batch import decimal, sha256
from compare_shared_cli import RSS_KIB, WALL_SECONDS
from generate import LEVELS, source_for
from measure_process import run_process

SCENARIOS = ("CacheA", "CacheB", "CacheC", "CacheD")
CLASSES = ("User=U2,U3,U4,U5", "Role=Viewer,Role2,Role3")
PROPERTY = "AuthorizationSafe"
WORK_LIMIT = 2_000_000_000
CACHE_LIMITS = {"keys": 16_384, "ordinals": 1_048_576}
ARMS = ((1, False), (1, True), (4, False), (4, True))


def workload() -> str:
    source = source_for(LEVELS["large"]).rstrip()
    if not source.endswith("}"):
        raise ValueError("authorization source must end with its model body")
    queries = "".join(
        f"  scenario {scenario} extends Repaired {{}}\n"
        f"  check {PROPERTY} in {scenario} expect holds\n"
        for scenario in SCENARIOS
    )
    return f"{source[:-1]}{queries}}}\n"


def verify(
    report: dict[str, Any], revision: str | None, digest: str, *, cached: bool
) -> list[dict[str, Any]]:
    request = report["request"]
    totals = report["totals"]
    expected_classes = [
        {"sort": sort, "members": members.split(",")}
        for sort, members in (entry.split("=") for entry in CLASSES)
    ]
    if (
        report["schema"] != "model-workbench/reduced-safety-batch/v1"
        or report["diagnostic"] is not None
        or report["engine"]["revision"] != revision
        or report["source_sha256"] != digest
        or request["work_limit_scope"] != "per_query"
        or decimal(request["work_limit"]) != WORK_LIMIT
        or request["binding_strategy"] != "membership"
        or request["classes"] != expected_classes
        or request["selection"]["filters"]
        != {"scenarios": list(SCENARIOS), "properties": [PROPERTY]}
        or request["selection"]["missing_combinations"] != "0"
        or request["share_safety"] is not False
        or request["save_traces"] is not False
        or request.get("empty_cache_limits") != (CACHE_LIMITS if cached else None)
        or any(
            decimal(totals[name]) != len(SCENARIOS) for name in ("queries", "completed", "passed")
        )
        or any(
            decimal(totals[name])
            for name in ("failed", "cutoffs", "diagnostics", "no_admissible_configuration")
        )
    ):
        raise ValueError("batch identity, cache limits or completion changed")

    evidence = []
    for scenario, row in zip(SCENARIOS, report["rows"], strict=True):
        check = row["check"]
        result = check["result"]
        bindings = row["binding_execution"]
        starts = sum(decimal(count) for count in bindings["started_groups"].values())
        if (
            row["query"]
            != {
                "scenario": scenario,
                "property": PROPERTY,
                "kind": "invariant",
                "expectation": "holds",
            }
            or check["status"] != "checked"
            or result["verdict"] != {"kind": "holds"}
            or result["judgement"] != "met"
            or row["trace"] is not None
            or decimal(result["work"]["replay"]) != 0
            or not 0 < decimal(result["work"]["used"]) <= WORK_LIMIT
            # Independent Large authorization quotient oracle.
            or decimal(result["representatives"]) != 9_265
            or decimal(result["generated_named_edges"]) != 45_312
            or decimal(bindings["planned_actions"]["membership"]) != 3
        ):
            raise ValueError("query order, binding eligibility or certified graph changed")
        hits = 0
        if cached:
            cache = row["empty_cache_execution"]
            hits = decimal(cache["hits"])
            if (
                cache["status"] != "ready"
                or hits == 0
                or decimal(cache["retained_keys"]) != CACHE_LIMITS["keys"]
                or decimal(cache["retained_ordinals"]) > CACHE_LIMITS["ordinals"]
                or decimal(cache["retention_limited_groups"]) == 0
            ):
                raise ValueError("the Large cache did not activate and saturate as intended")
        elif "empty_cache_execution" in row:
            raise ValueError("uncached arm emitted cache evidence")
        if starts + hits != 10 * 9_265:
            raise ValueError("each reachable representative must consider all ten action groups")
        evidence.append(
            {
                "query": row["query"],
                "check": check,
                "actions": bindings["planned_actions"],
                "candidates": bindings["candidates"],
                "prefix_rejections": bindings["prefix_rejections"],
                "groups": starts + hits,
            }
        )
    return evidence


def run_campaign(binary: Path, output: Path, revision: str | None) -> None:
    binary = binary.resolve(strict=True)
    version = subprocess.check_output([binary, "--version"], text=True, timeout=10).strip()
    if not version.endswith(f"(revision {revision or 'unknown'})"):
        raise ValueError("the provided CLI reports a different revision")
    binary_digest = sha256(binary)
    cores, quotas = cpu_capacity()
    if len(cores) < 4:
        raise ValueError("the cache campaign needs four distinct available CPU cores")
    cpus = [cpu for cpu, _ in cores[:4]]
    previous_affinity = os.sched_getaffinity(0)
    os.sched_setaffinity(0, cpus)
    try:
        measure(binary, version, binary_digest, output.resolve(), revision, cores[:4], quotas)
    finally:
        os.sched_setaffinity(0, previous_affinity)


def measure(
    binary: Path,
    version: str,
    binary_digest: str,
    output: Path,
    revision: str | None,
    cores: list[tuple[int, str]],
    quotas: list[str],
) -> None:
    output.mkdir()
    source = output / "authorization-large.model"
    source.write_text(workload(), encoding="utf-8")
    digest = sha256(source)
    (output / "campaign.json").write_text(
        json.dumps(
            {
                "revision": revision,
                "version": version,
                "binary_sha256": binary_digest,
                "source_sha256": digest,
                "cpu_affinity": cores,
                "observed_cpu_quotas": quotas,
                "work_limit_per_query": WORK_LIMIT,
                "sampled_rss_cutoff_kib": RSS_KIB,
                "wall_seconds": WALL_SECONDS,
                "cache_limits_per_query": CACHE_LIMITS,
                "trials": 4,
                "advisory": revision is None,
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    command = [
        str(binary),
        "check",
        str(source),
        "--all",
        "--reduce-safety",
        "--json",
        "--binding-strategy",
        "membership",
        "--property",
        PROPERTY,
        "--work-limit",
        str(WORK_LIMIT),
        *[flag for value in SCENARIOS for flag in ("--scenario", value)],
        *[flag for value in CLASSES for flag in ("--symmetry-class", value)],
    ]
    samples: dict[str, list[dict[str, float | int]]] = {}
    reference = None
    with (output / "trials.jsonl").open("x", encoding="utf-8") as index:
        for trial in range(4):
            for jobs, cached in balanced_order(trial, ARMS):
                label = f"{jobs}-{'cached' if cached else 'uncached'}"
                stem = f"{trial:02d}-{label}"
                stdout, stderr = output / f"{stem}.json", output / f"{stem}.stderr"
                arrival = RowArrival(stdout)
                flags = ["--jobs", str(jobs)]
                if cached:
                    flags.extend(("--empty-cache-limits", "16384,1048576"))
                measured = run_process(
                    [*command, *flags],
                    output,
                    stdout,
                    stderr,
                    WALL_SECONDS,
                    RSS_KIB,
                    observe_stdout=arrival.sample,
                )
                index.write(
                    json.dumps(
                        {
                            "trial": trial,
                            "arm": label,
                            "mode_flags": flags,
                            "stdout": stdout.name,
                            "stderr": stderr.name,
                            "measurement": asdict(measured),
                            "first_row_seconds": arrival.seconds,
                        }
                    )
                    + "\n"
                )
                index.flush()
                if measured.limit is not None or measured.exit_code != 0:
                    raise ValueError(f"{stem} did not complete")
                observed = verify(json.loads(stdout.read_bytes()), revision, digest, cached=cached)
                if reference is not None and reference != observed:
                    raise ValueError(f"{stem} changed ordered logical evidence")
                reference = observed
                if arrival.seconds is None or measured.sampled_child_peak_kib is None:
                    raise ValueError(f"{stem} lacks sampled RSS or first-row evidence")
                samples.setdefault(label, []).append(
                    {
                        "wall_seconds": measured.wall_seconds,
                        "cpu_seconds": measured.user_seconds + measured.system_seconds,
                        "first_row_seconds": arrival.seconds,
                        "sampled_child_peak_kib": measured.sampled_child_peak_kib,
                        "wait4_peak_rss_kib": measured.peak_rss_kib,
                    }
                )
    if (sha256(binary), sha256(source)) != (binary_digest, digest):
        raise ValueError("campaign input changed during measurement")
    summary = {
        arm: {key: median(row[key] for row in rows) for key in rows[0]}
        for arm, rows in samples.items()
    }
    (output / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if re.fullmatch(r"[a-f0-9]{40}", args.revision) is None:
        parser.error("expected an exact Workbench revision")
    run_campaign(args.binary, args.output, args.revision)


if __name__ == "__main__":
    main()

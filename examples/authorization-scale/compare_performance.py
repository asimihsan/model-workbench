# SPDX-License-Identifier: MPL-2.0
"""Interleave fresh native checkers at matched resource limits."""

import argparse
import hashlib
import json
import os
import platform
import re
import subprocess
import sys
from dataclasses import asdict
from itertools import permutations
from pathlib import Path
from typing import Any

from check_tlc import MODEL, QUERIES, TLC_SHA256
from check_tlc import run as run_tlc
from compare_projection import (
    AUTHORIZATION_SCOPES,
    SYMMETRY_CLASSES,
    Request,
    frozen_product_source,
    identity,
    json_object,
    validate,
)
from generate import LEVELS, named_scopes, source_for
from measure_process import run_process
from measure_reduced_check import run_reduced_check
from repaired_counts import repaired_counts


def sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def run_workbench(
    cli: Path,
    revision: str,
    source: Path,
    directory: Path,
    work_limit: int,
    seconds: int,
    rss_kib: int,
    *,
    solver: str | None = None,
) -> dict[str, Any]:
    directory.mkdir()
    command: list[str | Path] = [
        cli,
        "check",
        source,
        "--scenario",
        "Repaired",
        "--property",
        "AuthorizationSafe",
        "--work-limit",
        str(work_limit),
        "--json-v1",
    ]
    if solver is not None:
        command.extend(["--solver", solver])
    output = directory / "workbench.json"
    process = run_process(command, directory, output, directory / "stderr", seconds, rss_kib)
    if process.limit is not None:
        return asdict(process) | {"outcome": process.limit, "states": None, "transitions": None}
    if process.exit_code not in {0, 3}:
        raise ValueError(f"Unexpected Workbench exit status {process.exit_code} in {directory}")
    report = json.loads(output.read_text())
    check = report["result"]
    request = report["request"]
    if (
        report["schema"] != "model-workbench/check/v1"
        or report["engine"]["revision"] != revision
        or report["source_sha256"] != sha256(source)
        or report["diagnostic"] is not None
        or (request["scenario"], request["property"]) != ("Repaired", "AuthorizationSafe")
        or request["options"]["work_limit"] != str(work_limit)
        or (check["selection"]["scenario"], check["selection"]["property"])
        != ("Repaired", "AuthorizationSafe")
    ):
        raise ValueError(f"Unexpected Workbench result identity in {directory}")
    stats = check["stats"]
    work = int(stats["work"])
    verdict = check["verdict"]
    candidates = int(stats["candidates_started"])
    admitted = int(stats["admissible_instances"])
    if not (0 <= work <= work_limit and 0 <= admitted <= candidates <= 1) or (
        verdict == "holds" and admitted != 1
    ):
        raise ValueError(f"Unexpected Workbench work or fixed-binding counts in {directory}")
    if (process.exit_code, verdict) not in {(0, "holds"), (3, "cutoff")}:
        raise ValueError(f"Unexpected Workbench verdict {verdict!r} in {directory}")
    return asdict(process) | {
        "outcome": "holds" if verdict == "holds" else "work_cutoff",
        "states": int(stats["states"]),
        "transitions": int(stats["named_edges"]),
        "work": work,
        "structural_work": int(stats["structural_work"]),
        "transition_work": int(stats["transition_work"]),
        "candidate_settings": candidates,
        "legal_settings": admitted,
    }


def run_projected(
    lab: Path,
    request: Request,
    source: Path,
    directory: Path,
    seconds: int,
    rss_kib: int,
) -> dict[str, object]:
    directory.mkdir()
    stdout, stderr = directory / "projection.json", directory / "stderr"
    command: list[str | Path] = [
        lab,
        "projection",
        "projected-classes",
        source,
        request.scenario,
        request.property,
        str(request.limit),
        *(f"{sort}:{','.join(members)}" for sort, members in SYMMETRY_CLASSES[request.scope]),
    ]
    process = run_process(command, directory, stdout, stderr, seconds, rss_kib)
    if process.limit is not None:
        return asdict(process) | {
            "outcome": process.limit,
            "count_basis": "representative",
            "states": None,
            "transitions": None,
        }
    if process.exit_code != 0:
        raise ValueError(f"The projection Lab failed in {directory}")
    result = validate("projected-classes", request, json_object(stdout.read_bytes()))
    if result.outcome == "holds":
        # The non-prefix traversal charges each grounded binding before its guard.
        scope = AUTHORIZATION_SCOPES[request.scope]
        per_state = scope.users * (5 * scope.workspaces + scope.channels * (scope.roles + 4))
        if (
            result.analysis_work is None
            or result.search_work - result.analysis_work < result.states * per_state
        ):
            raise ValueError("Projected work falls below the grounded binding count")
    return asdict(process) | {
        "outcome": result.outcome,
        "cutoff": result.cutoff,
        "count_basis": "representative",
        "states": result.states,
        "transitions": result.edges,
        "work": result.work,
        "analysis_work": result.analysis_work,
    }


def projection_signature(row: dict[str, Any]) -> tuple[object, ...]:
    # Lab v1 calls an internal dependency limit a planning cutoff.
    cutoff = "planning" if row["cutoff"] == "dependency_analysis" else row["cutoff"]
    return (
        row["outcome"],
        cutoff,
        row["states"],
        row["transitions"],
        row["work"],
        row["analysis_work"],
    )


def graph(arm: str, measurement: dict[str, Any]) -> tuple[int, int] | None:
    if arm == "tlc":
        if measurement["outcome"] not in {
            "holds",
            "wall_cutoff",
            "rss_cutoff",
            "rss_inconclusive",
            "memory_cutoff",
        }:
            raise ValueError(f"Unexpected TLC result {measurement['outcome']!r}")
        if measurement["outcome"] == "holds":
            return int(measurement["distinct_states"]), int(measurement["states_generated"]) - 1
    elif measurement["outcome"] == "holds":
        return int(measurement["states"]), int(measurement["transitions"])
    return None


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    scopes = named_scopes()
    parser.add_argument("--scope", action="append", choices=scopes)
    parser.add_argument("--java", type=Path)
    parser.add_argument("--jar", type=Path)
    parser.add_argument("--workbench", type=Path, required=True)
    parser.add_argument(
        "--projection-lab",
        type=Path,
        help="add an independently checked projected-class arm built with behavioral-reduction-study",
    )
    parser.add_argument(
        "--reduced-check",
        action="store_true",
        help="compare exhaustive and reduced checks from one CLI against the projection Lab",
    )
    parser.add_argument(
        "--labeled-baseline",
        type=Path,
        help="compare ordinary checking from two CLI builds without TLC or the projection Lab",
    )
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--repeat", type=int, default=1)
    parser.add_argument("--seconds", type=int, default=10)
    parser.add_argument("--rss-mib", type=int, default=768)
    parser.add_argument("--heap-mib", type=int, default=512)
    parser.add_argument("--work", type=int, default=500_000_000)
    parser.add_argument("--cpu", type=int)
    parser.add_argument(
        "--require-exhaustion",
        action="store_true",
        help="fail after retaining all trials if any arm reaches a limit",
    )
    parser.add_argument(
        "--require-projected-completion",
        action="store_true",
        help="require every reduced CLI and Lab trial to exhaust, while allowing ordinary cutoffs",
    )
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("the benchmark requires Linux resource accounting")
    if min(args.repeat, args.seconds, args.rss_mib, args.work) < 1:
        parser.error("trial count and limits must be positive")
    if args.labeled_baseline is not None and (args.reduced_check or args.projection_lab):
        parser.error("--labeled-baseline cannot be combined with a reduction comparison")
    compare_tlc = not args.reduced_check and args.labeled_baseline is None
    if compare_tlc and not 0 < args.heap_mib < args.rss_mib:
        parser.error("Java heap must leave room for non-heap RSS")
    if not re.fullmatch(r"[0-9a-f]{40}", args.revision):
        parser.error("expected a full Workbench revision")
    scope_names = args.scope or list(LEVELS)
    if len(set(scope_names)) != len(scope_names):
        parser.error("each scope may appear only once")
    if args.require_projected_completion and not args.reduced_check:
        parser.error("--require-projected-completion requires --reduced-check")
    if args.reduced_check and args.projection_lab is None:
        parser.error("--reduced-check requires --projection-lab")
    if args.projection_lab is not None and set(scope_names) - SYMMETRY_CLASSES.keys():
        parser.error("choose scopes that have certified symmetry classes for the projection arm")
    available = os.sched_getaffinity(0)
    cpu = min(available) if args.cpu is None else args.cpu
    if cpu not in available:
        parser.error("selected CPU is outside this process's allowed set")
    os.sched_setaffinity(0, {cpu})
    cli = args.workbench.resolve(strict=True)
    baseline = args.labeled_baseline.resolve(strict=True) if args.labeled_baseline else None
    if baseline == cli:
        parser.error("the two labeled CLI builds must be distinct files")
    java = jar = None
    if compare_tlc:
        if args.java is None or args.jar is None:
            parser.error("the TLC comparison requires --java and --jar")
        java, jar = (path.resolve(strict=True) for path in (args.java, args.jar))
        if sha256(jar) != TLC_SHA256:
            parser.error("TLC jar checksum does not match")
    output = args.output.resolve()
    output.mkdir()
    preflight_source = output / "preflight.model"
    preflight_source.write_text(source_for(LEVELS["tiny"]), encoding="utf-8")
    preflight = run_workbench(
        cli, args.revision, preflight_source, output / "preflight", 5_000_000, 20, 768 * 1024
    )
    if graph("workbench", preflight) != repaired_counts(LEVELS["tiny"]):
        raise ValueError("Workbench preflight did not exhaust the Tiny reference graph")
    projection_lab = args.projection_lab.resolve(strict=True) if args.projection_lab else None
    receipt: dict[str, object] = {
        "workbench_revision": args.revision,
        "workbench_sha256": sha256(cli),
        "platform": platform.platform(),
        "cpu_affinity": cpu,
        "repeat": args.repeat,
        "require_exhaustion": args.require_exhaustion,
        "wall_limit_seconds": args.seconds,
        "rss_limit_kib": args.rss_mib * 1024,
        "workbench_work_limit": args.work,
        "rss_basis": "sampled_child_high_water_and_wait4_upper_bound",
    }
    input_hashes = {cli: receipt["workbench_sha256"]}
    if baseline is not None:
        baseline_digest = sha256(baseline)
        receipt["labeled_baseline_sha256"] = baseline_digest
        input_hashes[baseline] = baseline_digest
        for name, executable in (("workbench", cli), ("labeled-baseline", baseline)):
            help_result = subprocess.run(
                [executable, "--help"], capture_output=True, check=True, timeout=15
            )
            (output / f"{name}-help.txt").write_bytes(help_result.stdout)
    if java is not None and jar is not None:
        java_release = subprocess.run(
            [java, "-version"],
            capture_output=True,
            text=True,
            check=True,
            timeout=15,
        ).stderr.splitlines()[0]
        receipt.update(
            tlc_sha256=TLC_SHA256,
            tla_source_sha256=sha256(MODEL),
            java=java_release,
            java_heap_mib=args.heap_mib,
        )
        input_hashes.update({jar: TLC_SHA256, MODEL: receipt["tla_source_sha256"]})
    if projection_lab is not None:
        lab_build = identity(
            projection_lab,
            args.revision,
            frozen_product_source(args.revision, Path(__file__).resolve().parents[2]),
        )
        receipt["projection_lab"] = lab_build
        input_hashes[projection_lab] = lab_build["binary_sha256"]
    if args.reduced_check:
        receipt["reduced_check"] = True
        receipt["require_projected_completion"] = args.require_projected_completion
    (output / "benchmark.json").write_text(json.dumps(receipt, indent=2) + "\n")
    expected_graphs = {name: repaired_counts(scopes[name]) for name in scope_names}
    for name in scope_names:
        source = output / f"{name}.model"
        contents = source_for(scopes[name]).encode("utf-8")
        source.write_bytes(contents)
        input_hashes[source] = hashlib.sha256(contents).hexdigest()
    comparison_arm = (
        "reduced-check"
        if args.reduced_check
        else "labeled-baseline"
        if baseline is not None
        else "tlc"
    )
    triple_orders = tuple(permutations((comparison_arm, "workbench", "projected-classes")))
    incomplete = 0
    incomplete_projected = 0
    observed_projection: dict[str, tuple[object, ...]] = {}
    with (output / "trials.jsonl").open("w") as trials:
        for index in range(args.repeat):
            for offset, name in enumerate(scope_names):
                source = output / f"{name}.model"
                scope = scopes[name]
                run_dir = output / f"{name}-{index:02d}"
                run_dir.mkdir()
                if projection_lab is not None:
                    arms = triple_orders[(index + offset) % len(triple_orders)]
                else:
                    arms = (
                        (comparison_arm, "workbench")
                        if (index + offset) % 2 == 0
                        else ("workbench", comparison_arm)
                    )
                for arm in arms:
                    rss_kib = args.rss_mib * 1024
                    if arm == "tlc":
                        assert java is not None and jar is not None
                        result = run_tlc(
                            java,
                            jar,
                            run_dir,
                            scope,
                            QUERIES[0],
                            args.seconds,
                            args.heap_mib,
                            rss_kib,
                        )
                    elif projection_lab is not None and arm in {
                        "projected-classes",
                        "reduced-check",
                    }:
                        request = Request(
                            args.revision,
                            sha256(source),
                            name,
                            "Repaired",
                            "AuthorizationSafe",
                            args.work,
                        )
                        if arm == "reduced-check":
                            result = run_reduced_check(
                                cli,
                                request,
                                source,
                                run_dir / arm,
                                args.seconds,
                                rss_kib,
                            )
                        else:
                            result = run_projected(
                                projection_lab,
                                request,
                                source,
                                run_dir / arm,
                                args.seconds,
                                rss_kib,
                            )
                    else:
                        executable = baseline if arm == "labeled-baseline" else cli
                        assert executable is not None
                        result = run_workbench(
                            executable,
                            args.revision,
                            source,
                            run_dir / arm,
                            args.work,
                            args.seconds,
                            rss_kib,
                        )
                    print(
                        json.dumps(
                            {
                                "arm": arm,
                                "case": name,
                                "scope": scope.record(),
                                "trial": index,
                                "workbench_source_sha256": sha256(source),
                                **result,
                            }
                        ),
                        file=trials,
                        flush=True,
                    )
                    if arm in {"projected-classes", "reduced-check"}:
                        if result["limit"] is None:
                            native = projection_signature(result)
                            if observed_projection.setdefault(name, native) != native:
                                raise ValueError(
                                    f"Projected native result changed across {name} trials or arms"
                                )
                        if result["outcome"] != "holds":
                            incomplete += 1
                            incomplete_projected += 1
                        continue
                    counts = graph(arm, result)
                    if counts is None:
                        incomplete += 1
                    elif expected_graphs[name] != counts:
                        raise ValueError(
                            f"Exhausted graph disagrees for {name}, {arm}: "
                            f"expected {expected_graphs[name]}, observed {counts}"
                        )
    for path, digest in input_hashes.items():
        if sha256(path) != digest:
            raise ValueError(f"Benchmark input changed during measurement: {path}")
    if args.require_projected_completion and incomplete_projected:
        raise SystemExit(f"{incomplete_projected} reduced trials did not exhaust their graphs")
    if args.require_exhaustion and incomplete:
        raise SystemExit(f"{incomplete} authorization trials did not exhaust their graphs")


if __name__ == "__main__":
    main()

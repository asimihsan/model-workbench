# SPDX-License-Identifier: MPL-2.0
"""Measure the same action expansion policy before and after the refactor."""

import argparse
import hashlib
import json
import os
import sys
from dataclasses import asdict, dataclass
from pathlib import Path

from compare_projection import (
    INDEXED_CACHE,
    RESOURCE_TARGETS,
    SYMMETRY_CLASSES,
    Request,
    Result,
    frozen_product_source,
    identity,
    json_object,
    summary,
    validate,
)
from compare_safety_batch import sha256
from generate import LEVELS, source_for
from measure_process import Measurement, run_process

CASES = (
    ("tiny", "ordinary"),
    ("small", "ordinary"),
    ("medium", INDEXED_CACHE),
    ("large", INDEXED_CACHE),
)
PAIRS = 3
RSS_KIB = 768 * 1024


@dataclass(frozen=True)
class Build:
    arm: str
    revision: str
    lab: Path


def write_json(path: Path, report: object) -> None:
    path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


def checked_result(mode: str, request: Request, stdout: Path) -> tuple[Result, object]:
    raw = json_object(stdout.read_bytes())
    result = validate(mode, request, raw)
    if result.outcome != "holds":
        raise ValueError("every matched expansion trial must complete")
    return result, raw.get("empty_cache")


def compare_case(
    directory: Path,
    scope: str,
    mode: str,
    builds: tuple[Build, Build],
    cpu: int,
) -> None:
    seconds, work = RESOURCE_TARGETS[scope]
    classes = (
        tuple(f"{sort}:{','.join(members)}" for sort, members in SYMMETRY_CLASSES[scope])
        if mode == INDEXED_CACHE
        else ()
    )
    directory.mkdir()
    model = directory / "authorization.model"
    source = source_for(LEVELS[scope]).encode("utf-8")
    model.write_bytes(source)
    source_sha = hashlib.sha256(source).hexdigest()
    write_json(
        directory / "campaign.json",
        {"cpu": cpu, "mode": mode, "pairs": PAIRS, "seconds": seconds, "rss_kib": RSS_KIB},
    )
    results: dict[str, list[Measurement]] = {build.arm: [] for build in builds}
    matched: tuple[Result, object] | None = None
    with (directory / "trials.jsonl").open("x", encoding="utf-8") as index:
        for pair in range(PAIRS):
            for build in builds if pair % 2 == 0 else reversed(builds):
                prefix = f"{pair:03d}-{build.arm}"
                stdout = directory / f"{prefix}.json"
                stderr = directory / f"{prefix}.stderr"
                request = Request(
                    build.revision, source_sha, scope, "Repaired", "AuthorizationSafe", work
                )
                measurement = run_process(
                    [
                        build.lab,
                        "projection",
                        mode,
                        model,
                        request.scenario,
                        request.property,
                        str(work),
                        *classes,
                    ],
                    directory,
                    stdout,
                    stderr,
                    seconds,
                    RSS_KIB,
                )
                index.write(
                    json.dumps({"pair": pair, "arm": build.arm, "measurement": asdict(measurement)})
                    + "\n"
                )
                index.flush()
                if measurement.exit_code != 0 or measurement.limit is not None:
                    raise ValueError(f"{scope}/{prefix} failed or reached a process limit")
                observation = checked_result(mode, request, stdout)
                if matched is None:
                    matched = observation
                elif observation != matched:
                    raise ValueError(f"{scope}/{prefix} changed semantic results or accounting")
                results[build.arm].append(measurement)
    write_json(
        directory / "summary.json",
        {arm: {**summary(measurements), "cutoffs": {}} for arm, measurements in results.items()},
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    for arm in ("before", "after"):
        parser.add_argument(f"--{arm}-lab", required=True, type=Path)
        parser.add_argument(f"--{arm}-revision", required=True)
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("the campaign requires Linux process accounting")
    builds = (
        Build("before", args.before_revision, args.before_lab.resolve(strict=True)),
        Build("after", args.after_revision, args.after_lab.resolve(strict=True)),
    )
    if builds[0].revision == builds[1].revision:
        parser.error("expected distinct source revisions")
    checkout = Path(__file__).resolve().parents[2]
    identities = {
        build.arm: identity(
            build.lab, build.revision, frozen_product_source(build.revision, checkout)
        )
        for build in builds
    }
    for key in ("build_target", "build_rustc", "build_rustflags"):
        same = identities["before"][key]
        if (
            not isinstance(same, str)
            or (key != "build_rustflags" and not same)
            or same != identities["after"][key]
        ):
            raise ValueError(f"matched builds disagree on {key}")
    cpu = min(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {cpu})
    output = args.output.resolve()
    output.mkdir()
    write_json(output / "builds.json", identities)
    for scope, mode in CASES:
        compare_case(output / scope, scope, mode, builds, cpu)
    for build in builds:
        if sha256(build.lab) != identities[build.arm]["binary_sha256"]:
            raise ValueError(f"{build.arm} Lab binary changed during measurement")


if __name__ == "__main__":
    main()

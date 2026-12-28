# SPDX-License-Identifier: MPL-2.0
"""Compare two exact Workbench builds on the same authorization cases."""

import argparse
import json
import os
import platform
import re
import statistics
import sys
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import cast

from compare_performance import run_workbench, sha256
from generate import LEVELS, source_for
from repaired_counts import repaired_counts


@dataclass(frozen=True)
class Build:
    name: str
    executable: Path
    revision: str
    executable_sha256: str


@dataclass(frozen=True)
class Case:
    name: str
    work: int
    expected: str


@dataclass(frozen=True)
class Timing:
    wall: float
    cpu: float
    wait4_peak_kib: int
    sampled_peak_kib: int | None


CASES = (
    Case("tiny", 25_000_000, "holds"),
    Case("small", 500_000_000, "holds"),
    Case("medium", 25_000_000, "work_cutoff"),
)


def object_value(value: object) -> dict[str, object]:
    if not isinstance(value, dict):
        raise TypeError("Expected an object in the benchmark report")
    return cast(dict[str, object], value)


def count(value: object) -> int:
    if not isinstance(value, str) or not re.fullmatch(r"0|[1-9][0-9]*", value):
        raise ValueError("Expected a canonical count in the benchmark report")
    result = int(value)
    if result > (1 << 64) - 1:
        raise ValueError("Benchmark count exceeds u64")
    return result


def expected_selection(case: Case) -> dict[str, object]:
    scope = LEVELS[case.name]
    users = [f"U{user}" for user in range(scope.users)]
    channels = [f"channel{channel}" for channel in range(scope.channels)]
    spaces = [f"space{space}" for space in range(scope.workspaces)]

    def atom(sort: str, name: str) -> dict[str, object]:
        return {"kind": "atom", "value": {"sort": sort, "name": name}}

    bindings = {
        "owner": atom("User", "U0"),
        "guest": atom("User", "U1"),
        "sampledChannel": atom("Channel", "channel0"),
        "home": {
            "kind": "map",
            "value": [
                [atom("Channel", channel), atom("Workspace", spaces[scope.home(index)])]
                for index, channel in enumerate(channels)
            ],
        },
        "accessPolicy": atom("AccessPolicy", "ExactWorkspace"),
    } | {
        name: {"kind": "bool", "value": name == "permitOrdinaryGrant"}
        for name in (
            "selfGrant",
            "trustRevoked",
            "permitOrdinaryGrant",
            "delegatePromotion",
            "reviewPromotion",
        )
    }
    return {
        "model": "WorkspaceAccess",
        "scenario": "Repaired",
        "property": "AuthorizationSafe",
        "scope": {
            "User": users,
            "Channel": channels,
            "Workspace": spaces,
            "Role": ["Viewer", "Administrator", *(f"Role{i}" for i in range(2, scope.roles))],
            "AccessPolicy": ["ExactWorkspace", "AnyWorkspace", "StoredGrant"],
            "Phase": ["Pending", "Revoked", "Member", "Removed", "AcceptedRevoked"],
            "Endorsement": ["Empty", *(f"Endorsed({u}, {c})" for u in users for c in channels)],
        },
        "bindings": [{"name": name, "value": value} for name, value in bindings.items()],
    }


def canonical_json(value: object) -> str:
    # Python equality conflates False with 0, but those encode different bindings.
    return json.dumps(value, sort_keys=True, allow_nan=False)


def semantic_report(path: Path, case: Case) -> str:
    report = object_value(json.loads(path.read_bytes()))
    result = object_value(report["result"])
    engine = object_value(report["engine"])
    version = engine.get("version")
    if not isinstance(version, str) or not version:
        raise ValueError("Missing engine version in benchmark report")
    holds = case.expected == "holds"
    if (
        canonical_json(result.get("selection")) != canonical_json(expected_selection(case))
        or result.get("coverage") != "labeled"
        or result.get("expectation") != "holds"
        or result.get("judgement") != ("met" if holds else "unresolved")
        or result.get("verdict") != ("holds" if holds else "cutoff")
        or result.get("has_witness") is not False
        or result.get("instance", False) is not None
        or report.get("evidence")
        != {kind: {"status": "not_requested"} for kind in ("diagram", "instance", "trace")}
    ):
        raise ValueError(
            "Unexpected authorization scope, judgement or evidence in benchmark report"
        )

    stats = object_value(result["stats"])
    expected_graph = repaired_counts(LEVELS[case.name]) if holds else (4087, 6482)
    work = count(stats["work"])
    if (
        count(stats["candidates_started"]) != 1
        or count(stats["admissible_instances"]) != 1
        or (count(stats["states"]), count(stats["named_edges"])) != expected_graph
        or not 0 < work <= case.work
        or (not holds and work != case.work)
        or count(stats["structural_work"]) + count(stats["transition_work"]) != work
    ):
        raise ValueError("Unexpected authorization graph or work in benchmark report")

    # run_workbench checks the revision before we compare both arms and
    # all repetitions. Keep the reported engine version in that comparison.
    return canonical_json(
        report | {"engine": {key: value for key, value in engine.items() if key != "revision"}}
    )


def summarize(rows: list[Timing]) -> dict[str, float | int | None]:
    samples = [row.sampled_peak_kib for row in rows if row.sampled_peak_kib is not None]
    return {
        "median_wall_seconds": statistics.median(row.wall for row in rows),
        "median_cpu_seconds": statistics.median(row.cpu for row in rows),
        "median_wait4_peak_rss_upper_bound_kib": statistics.median(
            row.wait4_peak_kib for row in rows
        ),
        "median_sampled_child_peak_kib": statistics.median(samples) if samples else None,
        "sampled_child_peak_trials": len(samples),
    }


def compare(
    builds: tuple[Build, Build], output: Path, repeats: int, seconds: int, rss_kib: int
) -> None:
    output.mkdir()
    sources = {}
    timings: dict[str, dict[str, list[Timing]]] = {}
    reference: dict[str, str] = {}
    for case in CASES:
        source = output / f"{case.name}.model"
        source.write_text(source_for(LEVELS[case.name]), encoding="utf-8")
        sources[case.name] = source
        timings[case.name] = {build.name: [] for build in builds}

    (output / "experiment.json").write_text(
        json.dumps(
            {
                "builds": [
                    asdict(build) | {"executable": str(build.executable)} for build in builds
                ],
                "platform": platform.platform(),
                "cpu_affinity": sorted(os.sched_getaffinity(0)),
                "repeats": repeats,
                "wall_limit_seconds": seconds,
                "rss_limit_kib": rss_kib,
                "rss_basis": "sampled_child_high_water_and_wait4_upper_bound",
                "cases": [
                    asdict(case) | {"source_sha256": sha256(sources[case.name])} for case in CASES
                ],
            },
            indent=2,
        )
        + "\n"
    )
    with (output / "trials.jsonl").open("x", encoding="utf-8") as trials:
        for trial in range(repeats):
            for offset, case in enumerate(CASES):
                pair = output / f"{case.name}-{trial:02d}"
                pair.mkdir()
                order = builds if (trial + offset) % 2 == 0 else builds[::-1]
                for build in order:
                    measurement = run_workbench(
                        build.executable,
                        build.revision,
                        sources[case.name],
                        pair / build.name,
                        case.work,
                        seconds,
                        rss_kib,
                        solver="exhaustive",
                    )
                    row = {"case": case.name, "trial": trial, "build": build.name} | measurement
                    trials.write(json.dumps(row) + "\n")
                    trials.flush()
                    if measurement["outcome"] != case.expected:
                        raise ValueError(f"{build.name} {case.name}: unexpected outcome")
                    report = semantic_report(pair / build.name / "workbench.json", case)
                    if report != reference.setdefault(case.name, report):
                        raise ValueError(f"{case.name} trial {trial}: semantic reports differ")
                    timings[case.name][build.name].append(
                        Timing(
                            measurement["wall_seconds"],
                            measurement["user_seconds"] + measurement["system_seconds"],
                            measurement["peak_rss_kib"],
                            measurement["sampled_child_peak_kib"],
                        )
                    )

    if any(sha256(build.executable) != build.executable_sha256 for build in builds):
        raise ValueError("An executable changed during the experiment")
    summary = {
        case: {arm: summarize(rows) for arm, rows in arms.items()} for case, arms in timings.items()
    }
    (output / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("baseline", "candidate"):
        parser.add_argument(f"--{name}", type=Path, required=True)
        parser.add_argument(f"--{name}-revision", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--repeat", type=int, default=6)
    parser.add_argument("--seconds", type=int, default=45)
    parser.add_argument("--rss-mib", type=int, default=768)
    parser.add_argument("--cpu", type=int)
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("the benchmark requires Linux resource accounting")
    if args.repeat < 2 or args.repeat % 2 or min(args.seconds, args.rss_mib) < 1:
        parser.error("use a positive even trial count and positive resource limits")
    revisions = (args.baseline_revision, args.candidate_revision)
    if len(set(revisions)) != 2 or any(not re.fullmatch(r"[0-9a-f]{40}", rev) for rev in revisions):
        parser.error("expected two distinct full Workbench revisions")
    available = os.sched_getaffinity(0)
    cpu = min(available) if args.cpu is None else args.cpu
    if cpu not in available:
        parser.error("selected CPU is outside this process's allowed set")
    os.sched_setaffinity(0, {cpu})
    base, candidate = (path.resolve(strict=True) for path in (args.baseline, args.candidate))
    compare(
        (
            Build("baseline", base, revisions[0], sha256(base)),
            Build("candidate", candidate, revisions[1], sha256(candidate)),
        ),
        args.output.resolve(),
        args.repeat,
        args.seconds,
        args.rss_mib * 1024,
    )


if __name__ == "__main__":
    main()

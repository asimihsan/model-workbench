# SPDX-License-Identifier: MPL-2.0
"""Measure safety queries after one model preparation."""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
from dataclasses import asdict, dataclass
from itertools import permutations
from pathlib import Path
from typing import Any

from generate import LEVELS, source_for
from measure_process import run_process
from repaired_counts import repaired_counts

PROPERTIES = ("NoUnexpectedAdmin", "NoRevokedAcceptance", "AccessIsLocal")
CONJUNCTION = ("AuthorizationSafe",)
SCENARIO = "Repaired"
SCHEMA = "model-workbench-lab/independent-safety-batch/v1"
FIXED_SCHEMA = "model-workbench-lab/fixed-safety-batch/v1"
PROJECTED_SCHEMA = "model-workbench-lab/projected-safety-batch/v1"
SMALL_PROJECTED_GRAPH = (2_937, 12_772)


@dataclass(frozen=True)
class Arm:
    executable: Path
    instrumented: bool
    fixed_mode: str | None = None

    @property
    def projected(self) -> bool:
        return self.fixed_mode in ("projected-isolated", "projected-shared")

    @property
    def name(self) -> str:
        measurement = "phases" if self.instrumented else "timing"
        return f"{self.fixed_mode}-{measurement}" if self.fixed_mode else measurement


@dataclass(frozen=True)
class Campaign:
    output: Path
    revision: str
    work: int
    seconds: int
    rss_kib: int


def source_for_scope(scope: str) -> str:
    source = source_for(LEVELS[scope]).rstrip()
    head, ending, remainder = source.rpartition("}")
    if ending != "}" or remainder:
        raise ValueError("authorization source must end with its model body")
    checks = "".join(f"  check {name} in {SCENARIO} expect holds\n" for name in PROPERTIES)
    return f"{head}{checks}}}\n"


def schedule(trial: int) -> tuple[tuple[str, ...], ...]:
    # Every property occupies each prefix position, and the batch-size order
    # alternates over all six permutations rather than always warming size three.
    offset = trial % len(PROPERTIES)
    properties = PROPERTIES[offset:] + PROPERTIES[:offset]
    size_order = tuple(permutations((1, 2, 3)))[trial % 6]
    prefixes = tuple(
        tuple(name for name in PROPERTIES if name in properties[:size]) for size in size_order
    )
    # The conjunction visits the same graph once, with all three predicates.
    return (*prefixes, CONJUNCTION) if trial % 2 == 0 else (CONJUNCTION, *prefixes)


def sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def build_identity(arm: Arm, revision: str) -> dict[str, Any]:
    result = subprocess.run(
        [arm.executable, "identity"], capture_output=True, check=True, timeout=30
    )
    identity: dict[str, Any] = json.loads(result.stdout)
    features = set(identity["build_features"].split(",")) - {"", "DEFAULT"}
    expected_features = {"PHASE_EVENTS"} if arm.instrumented else set()
    if arm.fixed_mode:
        expected_features.add("SHARED_SAFETY_STUDY")
    if arm.projected:
        expected_features.add("BEHAVIORAL_REDUCTION_STUDY")
    if (
        identity["build_revision"] != revision
        or identity["build_profile"] != "release"
        or identity["allocator"] != "system"
        or identity["phase_events"] is not arm.instrumented
        or features != expected_features
        or identity["binary_sha256"] != sha256(arm.executable)
    ):
        raise ValueError(f"{arm.name} must use the expected revision-stamped release build")
    return identity


def decimal(value: object) -> int:
    if not isinstance(value, str) or not re.fullmatch(r"0|[1-9][0-9]*", value):
        raise ValueError(f"expected a canonical nonnegative counter, received {value!r}")
    return int(value)


def validate_phases(
    phases: dict[str, Any], required: str, elapsed_ns: int, expected_calls: int = 1
) -> None:
    if (
        phases["enabled"] is not True
        or phases["balanced"] is not True
        or phases["errors"]
        or decimal(phases["phases"][required]["calls"]) != expected_calls
    ):
        raise ValueError("phase evidence is incomplete")
    for phase in phases["phases"].values():
        if decimal(phase["calls"]) < 1 or not (
            0 <= decimal(phase["exclusive_ns"]) <= decimal(phase["inclusive_ns"]) <= elapsed_ns
        ):
            raise ValueError("phase time exceeds its enclosing observation")


def validate_fixed_results(
    report: dict[str, Any], arm: Arm, graph: tuple[int, int], work_limit: int
) -> dict[str, dict[str, Any]]:
    rows = report["rows"]
    if report["mode"] != arm.fixed_mode:
        raise ValueError("fixed safety batch used a different execution mode")
    check_ns = decimal(report["check_ns"])
    if arm.instrumented:
        validate_phases(report["phases"], "Elaborate", check_ns, len(rows))
    traversal = report["traversal"]
    if (traversal is not None) != (arm.fixed_mode == "shared"):
        raise ValueError("shared traversal evidence is missing or unexpected")
    results: dict[str, dict[str, Any]] = {}
    for row in rows:
        query, result = row["query"], row["result"]
        validate_query(query)
        if result.get("outcome") not in {"holds", "cutoff"} or result["witness"] is not None:
            raise ValueError("expected a repaired safety result or work cutoff")
        counts = (decimal(result["states"]), decimal(result["named_edges"]))
        work = decimal(result["work"])
        if work > work_limit or (result["outcome"] == "holds" and (work == 0 or counts != graph)):
            raise ValueError(
                "fixed check exceeded work allowance or disagreed with the graph oracle"
            )
        results[query["property"]] = result
    exhausted = all(result["outcome"] == "holds" for result in results.values())
    if traversal is not None:
        physical_work = decimal(traversal["work"])
        if physical_work > max(decimal(result["work"]) for result in results.values()):
            raise ValueError("shared physical traversal exceeded every logical budget")
        if exhausted and (
            decimal(traversal["named_edges"]) != graph[1] or (graph[0] > 0 and physical_work == 0)
        ):
            raise ValueError("shared traversal has inconsistent exhausted work or graph counters")
    if arm.instrumented and exhausted:
        visits = 1 if arm.fixed_mode == "shared" else len(results)
        phase = report["phases"]["phases"]
        if (
            decimal(phase["Initialization"]["calls"]) != visits
            or decimal(phase["Successors"]["calls"]) != visits * graph[0]
        ):
            raise ValueError("fixed checks visited a different number of graphs")
    return results


def validate_projected_results(
    report: dict[str, Any], arm: Arm, graph: tuple[int, int], work_limit: int
) -> dict[str, dict[str, Any]]:
    rows = report["rows"]
    if report["mode"] != arm.fixed_mode:
        raise ValueError("projected safety batch used a different execution mode")
    decimal(report["check_ns"])
    results: dict[str, dict[str, Any]] = {}
    for row in rows:
        query, result = row["query"], row["result"]
        validate_query(query)
        work = decimal(result["work"])
        if (
            result["outcome"] != "holds"
            or result["cutoff"] is not None
            or result["witness_actions"] is not None
            or decimal(result["replay_work"]) != 0
            or not 0 < decimal(result["analysis_work"]) <= work <= work_limit
            or (decimal(result["states"]), decimal(result["named_edges"])) != graph
        ):
            raise ValueError("projected batch disagreed with the graph or work oracle")
        results[query["property"]] = result
    traversals = report["traversals"]
    if arm.fixed_mode == "projected-isolated":
        if traversals != []:
            raise ValueError("isolated projected checks reported a shared traversal")
    elif (
        len(traversals) != 1
        or traversals[0]["requests"] != list(range(len(rows)))
        or any(type(index) is not int for index in traversals[0]["requests"])
        or decimal(traversals[0]["named_edges"]) != graph[1]
        or not 0
        < decimal(traversals[0]["work"])
        <= min(
            decimal(result["work"]) - decimal(result["analysis_work"])
            for result in results.values()
        )
    ):
        raise ValueError("projected batch did not share the complete certified walk")
    return results


def validate_query(query: dict[str, Any]) -> None:
    if (query["scenario"], query["kind"], query["expectation"]) != (
        SCENARIO,
        "invariant",
        "holds",
    ):
        raise ValueError("batch sample changed the expected safety query")


def validate_report(
    report: dict[str, Any],
    campaign: Campaign,
    arm: Arm,
    digest: str,
    properties: tuple[str, ...],
    graph: tuple[int, int],
) -> dict[str, dict[str, Any]]:
    schema = PROJECTED_SCHEMA if arm.projected else FIXED_SCHEMA if arm.fixed_mode else SCHEMA
    if (
        report["schema"] != schema
        or report["build_revision"] != campaign.revision
        or report["source_sha256"] != digest
        or report["phase_events"] is not arm.instrumented
        or report["work_limit"] != str(campaign.work)
    ):
        raise ValueError("batch sample did not match the requested revision, source, or mode")
    rows = report["rows"]
    if tuple(row["query"]["property"] for row in rows) != properties:
        raise ValueError("batch sample changed the source-ordered query inventory")
    setup_ns = decimal(report["setup_ns"])
    if arm.instrumented:
        validate_phases(report["preparation"], "Parse", setup_ns)
    if arm.projected:
        return validate_projected_results(report, arm, graph, campaign.work)
    if arm.fixed_mode:
        return validate_fixed_results(report, arm, graph, campaign.work)
    results = {}
    for row in rows:
        query, result = row["query"], row["result"]
        validate_query(query)
        check_ns = decimal(row["check_ns"])
        if result.get("outcome") not in {"holds", "cutoff"} or result["trace"] is not None:
            raise ValueError("expected a repaired safety result or work cutoff")
        work = decimal(result["work"])
        candidates = decimal(result["candidates_started"])
        admitted = decimal(result["admissible_instances"])
        if (
            work > campaign.work
            or work != decimal(result["structural_work"]) + decimal(result["transition_work"])
            or not 0 <= admitted <= candidates <= 1
        ):
            raise ValueError("query work or configuration accounting is inconsistent")
        if arm.instrumented:
            validate_phases(row["phases"], "Elaborate", check_ns)
        counts = (decimal(result["states"]), decimal(result["named_edges"]))
        if result["outcome"] == "holds" and (counts != graph or admitted != 1 or work == 0):
            raise ValueError("exhausted graph disagrees with the independent oracle")
        if (
            arm.instrumented
            and result["outcome"] == "holds"
            and (row["phases"]["phases"]["Successors"]["calls"] != result["states"])
        ):
            raise ValueError("exhausted query did not expand each reachable state once")
        results[query["property"]] = result
    return results


def sample(
    campaign: Campaign,
    arm: Arm,
    source: Path,
    directory: Path,
    properties: tuple[str, ...],
) -> dict[str, Any]:
    directory.mkdir()
    entry = ["batch-fixed", arm.fixed_mode] if arm.fixed_mode else ["batch-baseline"]
    command = [
        str(arm.executable),
        *entry,
        str(source),
        SCENARIO,
        str(campaign.work),
        *properties,
    ]
    output = directory / "report.json"
    measurement = run_process(
        command, directory, output, directory / "stderr", campaign.seconds, campaign.rss_kib
    )
    evidence: dict[str, Any] = {"command": command, "process": asdict(measurement)}
    (directory / "process.json").write_text(json.dumps(evidence, indent=2) + "\n")
    if measurement.limit is not None:
        return evidence
    if measurement.exit_code != 0:
        raise ValueError(f"batch sample failed in {directory}")
    evidence["report"] = json.loads(output.read_text())
    return evidence


def run_scope(campaign: Campaign, arms: tuple[Arm, ...], scope: str, repeat: int) -> bool:
    projected = arms[0].projected
    graph = SMALL_PROJECTED_GRAPH if projected else repaired_counts(LEVELS[scope])
    root = campaign.output / scope
    root.mkdir()
    source = root / "authorization.model"
    source.write_text(source_for_scope(scope), encoding="utf-8")
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    expected: dict[str, dict[str, Any]] = {}
    complete = True
    with (root / "trials.jsonl").open("x") as receipt:
        for trial in range(repeat):
            for properties in (PROPERTIES,) if projected else schedule(trial):
                for arm in arms if trial % 2 == 0 else reversed(arms):
                    size = "conjunction" if properties == CONJUNCTION else str(len(properties))
                    directory = root / f"{trial:02d}-{size}-{arm.name}"
                    row = sample(campaign, arm, source, directory, properties)
                    receipt.write(
                        json.dumps(
                            {"trial": trial, "arm": arm.name, "properties": properties, **row}
                        )
                        + "\n"
                    )
                    receipt.flush()
                    if "report" not in row:
                        complete = False
                        continue
                    results = validate_report(
                        row["report"], campaign, arm, digest, properties, graph
                    )
                    for name, result in results.items():
                        prior = expected.setdefault(name, result)
                        if result != prior:
                            raise ValueError(f"semantic drift across batch samples for {name}")
                        if result["outcome"] != "holds":
                            complete = False
    return complete


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lab", type=Path, required=True)
    parser.add_argument("--phase-lab", type=Path)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--scope", choices=("tiny", "small"), default="tiny")
    parser.add_argument("--repeat", type=int, default=6)
    parser.add_argument("--seconds", type=int, default=30)
    parser.add_argument("--rss-mib", type=int, default=768)
    parser.add_argument("--work", type=int, default=500_000_000)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--compare-shared", action="store_true")
    modes.add_argument("--projected-shared", action="store_true")
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("the campaign requires Linux process accounting")
    if not 1 <= args.repeat <= 30 or min(args.seconds, args.rss_mib, args.work) < 1:
        parser.error("set positive limits and between 1 and 30 trials")
    if not re.fullmatch(r"[0-9a-f]{40}", args.revision):
        parser.error("expected a full Workbench revision")
    cpu = min(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {cpu})
    lab = args.lab.resolve(strict=True)
    if args.projected_shared:
        if args.scope != "small" or args.phase_lab is not None:
            parser.error("the projected campaign uses Small and one uninstrumented lab")
        arms = (Arm(lab, False, "projected-isolated"), Arm(lab, False, "projected-shared"))
    else:
        if args.phase_lab is None:
            parser.error("provide a phase lab for the ordinary campaign")
        phase_lab = args.phase_lab.resolve(strict=True)
        modes = ("isolated", "shared") if args.compare_shared else (None,)
        arms = tuple(
            Arm(binary, instrumented, mode)
            for binary, instrumented in ((lab, False), (phase_lab, True))
            for mode in modes
        )
    campaign = Campaign(
        args.output.resolve(), args.revision, args.work, args.seconds, args.rss_mib * 1024
    )
    builds = {arm.name: build_identity(arm, args.revision) for arm in arms}
    for key in ("build_source_sha256", "build_target", "build_rustc", "build_rustflags"):
        if any(build[key] != builds[arms[0].name][key] for build in builds.values()):
            raise ValueError(f"lab builds differ in {key}")
    campaign.output.mkdir()
    (campaign.output / "campaign.json").write_text(
        json.dumps(
            {
                "revision": campaign.revision,
                "work_limit": str(campaign.work),
                "seconds": campaign.seconds,
                "rss_kib": campaign.rss_kib,
                "cpu": cpu,
                "scope": args.scope,
                "repeat": args.repeat,
                "compare_shared": args.compare_shared,
                **({"projected_shared": True} if args.projected_shared else {}),
                "binaries": builds,
            },
            indent=2,
        )
        + "\n"
    )
    complete = run_scope(campaign, arms, args.scope, args.repeat)
    if any(sha256(arm.executable) != builds[arm.name]["binary_sha256"] for arm in arms):
        raise ValueError("a lab binary changed during measurement")
    if not complete:
        raise SystemExit("some trials were incomplete; see retained campaign evidence")


if __name__ == "__main__":
    main()

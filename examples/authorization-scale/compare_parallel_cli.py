# SPDX-License-Identifier: MPL-2.0
"""Measure ordered batch workers against isolated and shared sequential checking."""

import argparse
import json
import os
import re
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path
from statistics import median
from typing import Any

from compare_safety_batch import (
    PROPERTIES,
    SMALL_PROJECTED_GRAPH,
    decimal,
    sha256,
    source_for_scope,
)
from compare_shared_cli import RSS_KIB, WALL_SECONDS, WORK_LIMIT
from generate import LEVELS
from measure_process import run_process
from repaired_counts import repaired_counts

ROWS_MARKER = b'"rows":['
MAX_ROW_OBSERVATION_BYTES = 1 << 20
TRIALS = 4


@dataclass(frozen=True)
class Query:
    scenario: str
    property: str
    graph: tuple[int, int]


@dataclass(frozen=True)
class Batch:
    scenarios: tuple[str, ...]
    properties: tuple[str, ...]
    queries: tuple[Query, ...]

    def flags(self) -> list[str]:
        return [
            flag
            for option, values in (("--scenario", self.scenarios), ("--property", self.properties))
            for name in values
            for flag in (option, name)
        ]


def workloads(*, combined: bool = False) -> dict[str, Batch]:
    graph = repaired_counts(LEVELS["small"])
    repaired = tuple(Query("Repaired", name, graph) for name in ("AuthorizationSafe", *PROPERTIES))
    properties = tuple(query.property for query in repaired)
    cases = {
        "shared-scenario": Batch(("Repaired",), properties, repaired),
        "mixed-scenarios": Batch(
            ("Repaired", "DelegateOnly", "ReviewOnly", "DenyAll"),
            properties,
            (
                repaired[0],
                Query("DelegateOnly", "NoUnexpectedAdmin", (40_325, 96_426)),
                Query("ReviewOnly", "NoUnexpectedAdmin", (40_325, 96_426)),
                Query("DenyAll", "AuthorizationSafe", (1_517, 3_042)),
                *repaired[1:],
            ),
        ),
    }
    if combined:
        sites = ("ParallelA", "ParallelB")
        cases["grouped-scenarios"] = Batch(
            sites,
            properties,
            tuple(Query(scenario, prop, graph) for scenario in sites for prop in properties),
        )
    return cases


def campaign_source(*, combined: bool = False) -> str:
    source = source_for_scope("small")
    if not combined:
        return source
    batch = workloads(combined=True)["grouped-scenarios"]
    extra = "  scenario ParallelA extends Repaired {}\n"
    extra += "  scenario ParallelB extends DelegateOnly {}\n"
    extra += "".join(
        f"  check {query.property} in {query.scenario} expect holds\n" for query in batch.queries
    )
    prefix = source.rstrip().removesuffix("}")
    return f"{prefix}{extra}}}\n"


@dataclass
class RowArrival:
    """Sample when the observer can decode the first complete report row."""

    output: Path
    seconds: float | None = None
    bytes_seen: int = 0

    def sample(self, elapsed: float) -> None:
        if self.seconds is not None or self.bytes_seen >= MAX_ROW_OBSERVATION_BYTES:
            return
        available = self.output.stat().st_size
        if available <= self.bytes_seen:
            return
        with self.output.open("rb") as stream:
            prefix = stream.read(min(available, MAX_ROW_OBSERVATION_BYTES))
        self.bytes_seen = len(prefix)
        _, marker, rows = prefix.partition(ROWS_MARKER)
        if not marker:
            return
        try:
            row, _ = json.JSONDecoder().raw_decode(rows.decode("utf-8"))
        except UnicodeDecodeError, json.JSONDecodeError:
            return
        if isinstance(row, dict) and "query" in row:
            self.seconds = elapsed


def verify_report(report: dict[str, Any], batch: Batch, revision: str, digest: str) -> list[int]:
    request = report["request"]
    totals = report["totals"]
    if (
        report["schema"] != "model-workbench/check-selection/v1"
        or report["diagnostic"] is not None
        or report["source_sha256"] != digest
        or report["engine"]["revision"] != revision
        or request["solver"] != "exhaustive"
        or request["work_limit_scope"] != "per_query"
        or decimal(request["work_limit"]) != WORK_LIMIT
        or request["selection"]["filters"]
        != {"scenarios": list(batch.scenarios), "properties": list(batch.properties)}
        or decimal(request["selection"]["missing_combinations"])
        != len(batch.scenarios) * len(batch.properties) - len(batch.queries)
        or any(
            decimal(totals[name]) != len(batch.queries)
            for name in ("queries", "completed", "passed")
        )
        or any(
            decimal(totals[name])
            for name in ("failed", "cutoffs", "diagnostics", "no_admissible_configuration")
        )
    ):
        raise ValueError("Batch report changed identity, coverage or completion")

    work = []
    for row, query in zip(report["rows"], batch.queries, strict=True):
        result = row["result"]
        evidence = result["evidence"]
        stats = evidence["stats"]
        spent = decimal(stats["work"])
        if (
            (row["query"]["scenario"], row["query"]["property"]) != (query.scenario, query.property)
            or (result["selection"]["scenario"], result["selection"]["property"])
            != (query.scenario, query.property)
            or row["status"] != "checked"
            or result["source_sha256"] != digest
            or result["verdict"] != "holds"
            or result["solver"]["selected"] != "exhaustive"
            or evidence["kind"] != "exhaustive"
            or evidence["coverage"] != "labeled"
            or evidence["witness"] is not None
            or evidence["lasso"] is not None
            or (decimal(stats["states"]), decimal(stats["named_edges"])) != query.graph
            or not 0 < spent <= WORK_LIMIT
        ):
            raise ValueError("Unexpected batch row order, graph or result")
        if query.scenario in ("ParallelA", "ParallelB"):
            for name, expected in (
                ("delegatePromotion", query.scenario == "ParallelB"),
                ("reviewPromotion", False),
            ):
                selected = [
                    binding["value"]
                    for binding in result["selection"]["bindings"]
                    if binding["name"] == name
                ]
                if (
                    len(selected) != 1
                    or selected[0]["kind"] != "bool"
                    or selected[0]["value"] is not expected
                ):
                    raise ValueError("Grouped scope changed the selected promotion bindings")
        work.append(spent)
    return work


def verify_reduced_report(
    report: dict[str, Any], batch: Batch, revision: str, digest: str, *, shared: bool
) -> list[int]:
    request = report["request"]
    totals = report["totals"]
    if (
        report["schema"] != "model-workbench/reduced-safety-batch/v1"
        or report["model"] != "WorkspaceAccess"
        or not isinstance(report["engine"]["version"], str)
        or not report["engine"]["version"]
        or report["diagnostic"] is not None
        or report["source_sha256"] != digest
        or report["engine"]["revision"] != revision
        or request["work_limit_scope"] != "per_query"
        or decimal(request["work_limit"]) != WORK_LIMIT
        or request["share_safety"] is not shared
        or request["save_traces"] is not False
        or request["classes"] != []
        or request["selection"]["filters"]
        != {"scenarios": list(batch.scenarios), "properties": list(batch.properties)}
        or decimal(request["selection"]["missing_combinations"])
        != len(batch.scenarios) * len(batch.properties) - len(batch.queries)
        or any(
            decimal(totals[name]) != len(batch.queries)
            for name in ("queries", "completed", "passed")
        )
        or any(
            decimal(totals[name])
            for name in ("failed", "cutoffs", "diagnostics", "no_admissible_configuration")
        )
    ):
        raise ValueError("Reduced batch changed identity, coverage or completion")

    declared = request["selection"]["declared"]
    if not isinstance(declared, list) or [row["query"] for row in report["rows"]] != [
        query
        for query in declared
        if query["scenario"] in batch.scenarios and query["property"] in batch.properties
    ]:
        raise ValueError("Reduced batch selection does not match the declared queries")

    work = []
    for row, query in zip(report["rows"], batch.queries, strict=True):
        checked = row["check"]
        result = checked["result"]
        spent = decimal(result["work"]["used"])
        states = decimal(result["representatives"])
        edges = decimal(result["generated_named_edges"])
        if (
            row["query"]
            != {
                "scenario": query.scenario,
                "property": query.property,
                "kind": "invariant",
                "expectation": "holds",
            }
            or checked["status"] != "checked"
            or result["verdict"] != {"kind": "holds"}
            or result["expectation"] != "holds"
            or result["judgement"] != "met"
            or row["trace"] is not None
            or not 0 < decimal(result["work"]["analysis"]) <= spent <= WORK_LIMIT
            or decimal(result["work"]["replay"]) != 0
            or (states, edges)
            != ((209, 652) if query.scenario == "DenyAll" else SMALL_PROJECTED_GRAPH)
        ):
            raise ValueError("Unexpected reduced batch row, graph or result")
        work.append(spent)
    return work


def cpu_capacity() -> tuple[list[tuple[int, str]], list[str]]:
    """Use distinct allowed cores and record any visible cgroup v2 quotas."""
    distinct: dict[str, int] = {}
    for cpu in sorted(os.sched_getaffinity(0)):
        topology = Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list")
        if topology.is_file():
            distinct.setdefault(topology.read_text().strip(), cpu)
    root = Path("/sys/fs/cgroup")
    group = next(
        (
            line.removeprefix("0::/")
            for line in Path("/proc/self/cgroup").read_text().splitlines()
            if line.startswith("0::/")
        ),
        "",
    )
    quotas = []
    allowed = len(distinct)
    for current in (root / group, *(root / group).parents):
        if not current.is_relative_to(root):
            break
        budget = current / "cpu.max"
        if budget.is_file():
            line = budget.read_text().strip()
            quota, period = line.split()
            quotas.append(line)
            if quota != "max":
                allowed = min(allowed, max(1, int(quota) // int(period)))
    return [(cpu, group) for group, cpu in distinct.items()][:allowed], quotas


def arm_order(trial: int, *, combined: bool = False) -> tuple[str, ...]:
    arms = ("one", "combined" if combined else "two", "four", "shared")
    return balanced_order(trial, arms)


def balanced_order[T](trial: int, arms: tuple[T, T, T, T]) -> tuple[T, ...]:
    # Balance each arm's position and immediate predecessor across four trials.
    return tuple(arms[(trial + index) % len(arms)] for index in (0, 1, 3, 2))


def run_case(
    command: list[str],
    directory: Path,
    batch: Batch,
    revision: str,
    digest: str,
    *,
    combined: bool = False,
    reduced: bool = False,
) -> dict[str, Any]:
    directory.mkdir()
    reference: tuple[bytes, bytes] | None = None
    samples: dict[str, list[dict[str, Any]]] = {arm: [] for arm in arm_order(0, combined=combined)}
    with (directory / "trials.jsonl").open("x", encoding="utf-8") as index:
        for trial in range(TRIALS):
            for arm in arm_order(trial, combined=combined):
                extra = {
                    "shared": ["--share-safety"],
                    "one": ["--jobs", "1"],
                    "two": ["--jobs", "2"],
                    "four": ["--jobs", "4"],
                    "combined": ["--share-safety", "--jobs", "4"],
                }[arm]
                stem = f"{trial:02d}-{arm}"
                stdout, stderr = directory / f"{stem}.json", directory / f"{stem}.stderr"
                arrival = RowArrival(stdout)
                measured = run_process(
                    [*command, *batch.flags(), *extra],
                    directory,
                    stdout,
                    stderr,
                    WALL_SECONDS,
                    RSS_KIB,
                    observe_stdout=arrival.sample,
                )
                row = {
                    "trial": trial,
                    "arm": arm,
                    "stdout": stdout.name,
                    "stderr": stderr.name,
                    "measurement": asdict(measured),
                    "first_row_seconds": arrival.seconds,
                    **({"mode_flags": extra} if combined else {}),
                }
                if measured.limit is not None or measured.exit_code != 0:
                    index.write(json.dumps(row) + "\n")
                    raise ValueError(f"{directory.name}/{stem} did not complete")
                observed = stdout.read_bytes(), stderr.read_bytes()
                try:
                    report = json.loads(observed[0])
                    if reduced:
                        row["work"] = verify_reduced_report(
                            report, batch, revision, digest, shared="--share-safety" in extra
                        )
                        # The request records whether sharing was requested.
                        # Every result and all other metadata must agree.
                        report["request"]["share_safety"] = False
                        observed = json.dumps(report).encode(), observed[1]
                    else:
                        row["work"] = verify_report(report, batch, revision, digest)
                    if reference is not None and observed != reference:
                        raise ValueError("Batch report changed with the execution mode")
                    if arrival.seconds is None:
                        raise ValueError("First complete row was not observed")
                except KeyError, TypeError, ValueError:
                    index.write(json.dumps(row) + "\n")
                    raise
                reference = observed
                index.write(json.dumps(row) + "\n")
                samples[arm].append(row)
    return {
        arm: {
            "wall_seconds_median": median(row["measurement"]["wall_seconds"] for row in rows),
            "cpu_seconds_median": median(
                row["measurement"]["user_seconds"] + row["measurement"]["system_seconds"]
                for row in rows
            ),
            "first_row_seconds_median": median(row["first_row_seconds"] for row in rows),
            "wait4_peak_rss_kib": max(row["measurement"]["peak_rss_kib"] for row in rows),
        }
        for arm, rows in samples.items()
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", type=Path, required=True)
    strategy = parser.add_mutually_exclusive_group()
    strategy.add_argument("--combined", action="store_true")
    strategy.add_argument("--reduced", action="store_true")
    args = parser.parse_args()
    combined = args.combined or args.reduced
    revision = args.revision
    if re.fullmatch(r"[a-f0-9]{40}", revision) is None:
        parser.error("expected an exact Workbench revision")
    binary = args.binary.resolve(strict=True)
    version = subprocess.check_output([binary, "--version"], text=True, timeout=10).strip()
    if not version.endswith(f"(revision {revision})"):
        raise ValueError("Batch benchmark requires an exact revision-stamped CLI")
    binary_digest = sha256(binary)
    available, quotas = cpu_capacity()
    if len(available) < 4:
        raise ValueError("The four-worker campaign requires four distinct allowed CPU cores")
    cpus = [cpu for cpu, _ in available[:4]]
    siblings = [group for _, group in available[:4]]
    os.sched_setaffinity(0, cpus)
    if os.sched_getaffinity(0) != set(cpus):
        raise ValueError("The requested CPU affinity was not applied")

    output = args.output.resolve()
    output.mkdir()
    source = output / "authorization-small.model"
    source.write_text(campaign_source(combined=combined), encoding="utf-8")
    digest = sha256(source)
    (output / "campaign.json").write_text(
        json.dumps(
            {
                "revision": revision,
                "version": version,
                "binary_sha256": binary_digest,
                "source_sha256": digest,
                "cpu_affinity": cpus,
                "thread_sibling_groups": siblings,
                "observed_cpu_quotas": quotas,
                "work_limit": str(WORK_LIMIT),
                "wall_seconds": WALL_SECONDS,
                "rss_kib": RSS_KIB,
                "trials": TRIALS,
                "first_row_basis": "sampled complete JSON row",
                **(
                    {"strategy": "parallel-shared-reduced"}
                    if args.reduced
                    else {"strategy": "parallel-shared"}
                    if args.combined
                    else {}
                ),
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
        "--json",
        *(["--reduce-safety"] if args.reduced else ["--solver", "exhaustive"]),
        "--work-limit",
        str(WORK_LIMIT),
    ]
    results = {
        name: run_case(
            command, output / name, batch, revision, digest, combined=combined, reduced=args.reduced
        )
        for name, batch in workloads(combined=combined).items()
    }
    if (sha256(binary), sha256(source)) != (binary_digest, digest):
        raise ValueError("Benchmark input changed during measurement")
    (output / "summary.json").write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()

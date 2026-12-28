"""Verify and measure owned and ordinary search on the public quorum model."""

from __future__ import annotations

import argparse
import hashlib
import json
import resource
import statistics
import subprocess
import sys
import time
from collections.abc import Sequence
from itertools import product
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from structural_benchmark_records import JsonObject, MetricName, PaxosSample

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "examples/flexible-paxos/quorums.model"
QUORUMS = ("P1a", "P1b", "P2a", "P2b")
ACCEPTORS = ("A", "B", "C", "D")
QUERIES = (
    ("Permissive", "BadCrossPhase"),
    ("Safe", "SamePhaseDisjoint"),
    ("Safe", "SingleFailureAvailable"),
    ("Safe", "BadCrossPhase"),
    ("Permissive", "NoDesign"),
    ("Safe", "NoDesign"),
)
ROBUST = 2
OWNED_LIMIT = 5_000_000
# Match the existing exhaustive named-quorum acceptance run's ceiling.
ORDINARY_LIMIT = 500_000_000


def require(ok: object, message: str) -> None:
    if not ok:
        raise ValueError(message)


def classification(rows: Sequence[int]) -> tuple[bool, bool, bool]:
    a, b, c, d = rows
    legal = all(rows) and a != b and c != d
    cross = all((a & c, a & d, b & c, b & d))
    available = all(
        (not a & bit or not b & bit) and (not c & bit or not d & bit) for bit in (1, 2, 4, 8)
    )
    return legal, cross, available


def matches(rows: Sequence[int], prop: str) -> bool:
    a, b, c, d = rows
    _, cross, available = classification(rows)
    return {
        "BadCrossPhase": not cross,
        "SamePhaseDisjoint": not a & b or not c & d,
        "SingleFailureAvailable": available,
        "NoDesign": False,
    }[prop]


def oracle() -> list[int]:
    expectations = [0] * len(QUERIES)
    permissive = safe = 0
    for rows in product(range(16), repeat=4):
        legal, cross, _ = classification(rows)
        if not legal:
            continue
        permissive += 1
        safe += cross
        for i, (scenario, prop) in enumerate(QUERIES):
            expectations[i] += (scenario == "Permissive" or cross) and matches(rows, prop)
    require(
        (permissive, safe, expectations) == (44_100, 17_648, [26_452, 3_240, 24, 0, 0, 0]),
        "independent quorum oracle counts changed",
    )
    return expectations


def decode_design(instance: JsonObject, scenario: str) -> list[int]:
    require(
        instance["scope"] == {"Acceptor": list(ACCEPTORS), "Quorum": list(QUORUMS)},
        "instance scope differs from the quorum model",
    )
    bindings = {binding["name"]: binding["value"] for binding in instance["bindings"]}
    require(
        len(instance["bindings"]) == 2
        and set(bindings) == {"requireCross", "members"}
        and bindings["requireCross"] == {"kind": "bool", "value": scenario == "Safe"}
        and bindings["members"]["kind"] == "set",
        "instance does not bind the selected policy and relation",
    )
    rows = [0] * 4
    for edge in bindings["members"]["value"]:
        left, right = edge["value"]
        require(
            edge["kind"] == "record"
            and left["kind"] == right["kind"] == "atom"
            and left["value"]["sort"] == "Quorum"
            and right["value"]["sort"] == "Acceptor",
            "invalid typed membership edge",
        )
        quorum = QUORUMS.index(left["value"]["name"])
        bit = 1 << ACCEPTORS.index(right["value"]["name"])
        require(not rows[quorum] & bit, "duplicate membership edge")
        rows[quorum] |= bit
    legal, cross, _ = classification(rows)
    require(legal and (scenario == "Permissive" or cross), "witness violates the facts")
    return rows


def measure(cli: Path, revision: str, index: int, mode: str, limit: int) -> PaxosSample:
    scenario, prop = QUERIES[index]
    args = [
        cli,
        "check",
        SOURCE,
        "--scenario",
        scenario,
        "--property",
        prop,
        "--json-v1",
        "--work-limit",
        str(limit),
    ]
    if mode == "owned":
        args += ["--solver", "owned"]
    digest = hashlib.sha256(SOURCE.read_bytes()).hexdigest()
    start = time.monotonic()
    result = subprocess.run(args, capture_output=True, check=False, timeout=150)
    wall = time.monotonic() - start
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    data = json.loads(result.stdout)
    require(
        data["source_sha256"] == digest and data["engine"]["revision"] == revision,
        "result identifies a different source or engine",
    )
    require(
        data["diagnostic"] is None, f"{mode} {scenario}/{prop} diagnostic: {data['diagnostic']}"
    )
    if mode == "owned":
        require(
            data["schema"] == "model-workbench/owned-structural-check/v1"
            and (data["scenario"], data["property"], data["work_limit"])
            == (scenario, prop, str(limit)),
            "unexpected owned query result identity",
        )
        verdict = data["outcome"].replace("_", "-")
        instance = data["instance"]
        work = {key: data[key] for key in ("target", "facts", "verification")}
        basis = data["evidence_basis"]
        if verdict in {"instance-found", "instance-not-found"}:
            expected_basis = (
                "typed_target_witness"
                if verdict == "instance-found"
                else "solver_unsat_and_typed_facts_witness"
            )
            require(
                basis == expected_basis and work["verification"] is not None,
                "owned result lacks typed verification",
            )
    else:
        request = data["request"]
        require(
            data["schema"] == "model-workbench/check/v1"
            and (request["scenario"], request["property"], request["options"]["work_limit"])
            == (scenario, prop, str(limit)),
            "unexpected ordinary query result identity",
        )
        report = data["result"]
        selection = report["selection"]
        require(
            (selection["scenario"], selection["property"]) == (scenario, prop),
            "ordinary result selection differs from the request",
        )
        verdict, instance, work = report["verdict"], report["instance"], report["stats"]
        basis = report["coverage"]
    rows = None
    if instance is not None and verdict in {"instance-found", "instance-not-found"}:
        rows = decode_design(instance, scenario)
        require(
            matches(rows, prop) == (verdict == "instance-found"),
            "typed configuration disagrees with the independent oracle",
        )
    else:
        require(
            verdict != "instance-found"
            and not (mode == "owned" and verdict == "instance-not-found"),
            "completed owned result lacks a typed configuration",
        )
    return {
        "index": index,
        "mode": mode,
        "limit": limit,
        "exit_code": result.returncode,
        "verdict": verdict,
        "work": work,
        "evidence_basis": basis,
        "wall_seconds": wall,
        "cpu_seconds": usage.ru_utime + usage.ru_stime,
        "child_high_water_rss_kib": usage.ru_maxrss,
        "named_membership_masks": rows,
    }


def check_extra_controls(cli: Path, revision: str) -> None:
    def check(source: Path, scenario: str, prop: str, code: int, *flags: str | Path) -> JsonObject:
        process = subprocess.run(
            [cli, "check", source, "--scenario", scenario, "--property", prop, "--json-v1", *flags],
            capture_output=True,
            check=False,
            timeout=150,
        )
        data = json.loads(process.stdout)
        require(
            process.returncode == code and data["diagnostic"] is None,
            f"control {prop} returned an unexpected result",
        )
        require(
            data["engine"]["revision"] == revision
            and data["source_sha256"] == hashlib.sha256(source.read_bytes()).hexdigest(),
            f"control {prop} identifies a different source or engine",
        )
        return data

    with TemporaryDirectory() as directory:
        derived = Path(directory) / "pinned-control.model"
        text = SOURCE.read_text().rstrip()
        require(text.endswith("}"), "quorum source does not terminate the model")
        derived.write_text(
            text[:-1]
            + """
  predicate UnsafeAfterFailure = SamePhaseDisjoint and not SingleFailureAvailable
  find instance UnsafeAfterFailure in Safe
}
"""
        )
        pin = Path(directory) / "control.instance.json"
        control = check(
            derived,
            "Safe",
            "UnsafeAfterFailure",
            0,
            "--work-limit",
            str(ORDINARY_LIMIT),
            "--instance-out",
            pin,
        )
        rows = decode_design(control["result"]["instance"], "Safe")
        require(
            matches(rows, "SamePhaseDisjoint") and not matches(rows, "SingleFailureAvailable"),
            "pinned control is not a legal design that loses availability",
        )
        pinned = check(derived, "Safe", "SingleFailureAvailable", 1, "--instance", pin)
        require(
            pinned["result"]["verdict"] == "instance-not-found",
            "typed evaluator did not reject availability in the pinned design",
        )
    facts = check(
        ROOT / "examples/structural-proof/inconsistent.model", "S", "Valid", 2, "--solver", "owned"
    )
    require(
        facts["outcome"] == "no_admissible_configuration" and facts["instance"] is None,
        "inconsistent facts were reported as a query negative",
    )
    print(
        json.dumps({"pinned_nonrobust_design": rows, "inconsistent_facts": facts["outcome"]}),
        flush=True,
    )


def paired_comparison(cli: Path, revision: str, trial_count: int) -> None:
    expected = oracle()
    source_digest = hashlib.sha256(SOURCE.read_bytes()).hexdigest()
    cli_digest = hashlib.sha256(cli.read_bytes()).hexdigest()

    def sample(index: int, mode: str, limit: int) -> PaxosSample:
        # A fresh interpreter has one child and never accumulates the peak
        # of another solve. The launch can retain a pre-exec memory floor.
        command = [
            sys.executable,
            "-I",
            "-B",
            __file__,
            cli,
            revision,
            "--sample",
            str(index),
            mode,
            str(limit),
        ]
        return json.loads(subprocess.check_output(command))

    check_extra_controls(cli, revision)
    cutoff = sample(ROBUST, "ordinary", OWNED_LIMIT)
    require(
        (cutoff["exit_code"], cutoff["verdict"]) == (3, "cutoff"), "default ordinary cutoff changed"
    )
    print(json.dumps({"ordinary_default": cutoff}), flush=True)
    for index, count in enumerate(expected):
        wanted = (0, "instance-found") if count else (1, "instance-not-found")
        for mode, limit in (("ordinary", ORDINARY_LIMIT), ("owned", OWNED_LIMIT)):
            row = sample(index, mode, limit)
            print(json.dumps(row | {"kind": "control", "oracle_matches": count}), flush=True)
            require(
                (row["exit_code"], row["verdict"]) == wanted, "query did not complete as expected"
            )
    results: dict[str, list[PaxosSample]] = {"ordinary": [], "owned": []}
    for trial in range(trial_count):
        order = ("ordinary", "owned") if trial % 2 == 0 else ("owned", "ordinary")
        for mode in order:
            row = sample(ROBUST, mode, 20_000_000 if mode == "ordinary" else OWNED_LIMIT)
            print(json.dumps(row | {"kind": "trial", "trial": trial}), flush=True)
            require(
                (row["exit_code"], row["verdict"]) == (0, "instance-found"),
                "trial did not complete",
            )
            results[mode].append(row)
    quantities: tuple[MetricName, ...] = ("wall_seconds", "cpu_seconds", "child_high_water_rss_kib")

    def summarize(rows: Sequence[PaxosSample]) -> dict[str, dict[str, int | float]]:
        measures = {}
        for quantity in quantities:
            readings = sorted(row[quantity] for row in rows)
            measures[quantity] = {
                "median": statistics.median(readings),
                "p95": readings[(95 * len(readings) + 99) // 100 - 1],
            }
        return measures

    require(
        (source_digest, cli_digest)
        == (
            hashlib.sha256(SOURCE.read_bytes()).hexdigest(),
            hashlib.sha256(cli.read_bytes()).hexdigest(),
        ),
        "benchmark source or executable changed during the run",
    )
    print(
        json.dumps(
            {
                "engine_revision": revision,
                "oracle_counts": expected,
                "measurements": {k: summarize(v) for k, v in results.items()},
                "measurement_scope": "fresh_cli_process",
                "source_sha256": source_digest,
                "cli_sha256": cli_digest,
                "trials_per_mode": trial_count,
            }
        )
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("revision")
    parser.add_argument("--trials", type=int, choices=range(1, 31), default=30)
    parser.add_argument("--sample", nargs=3, metavar=("QUERY", "MODE", "WORK_LIMIT"))
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    if args.sample:
        index, mode, limit = args.sample
        print(json.dumps(measure(cli, args.revision, int(index), mode, int(limit))))
    else:
        paired_comparison(cli, args.revision, args.trials)


if __name__ == "__main__":
    main()

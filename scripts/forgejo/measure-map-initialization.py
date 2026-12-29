# SPDX-License-Identifier: MPL-2.0
"""Measure certified map initialization and enumeration on equivalent models."""

import argparse
import hashlib
import json
import os
import platform
from dataclasses import asdict
from itertools import permutations
from pathlib import Path
from runpy import run_path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
RUN_PROCESS = run_path(str(ROOT / "examples/authorization-scale/measure_process.py"))["run_process"]
SIZES = (3, 6, 9, 10)
WORK = 5_000_000
ARMS = {"literal": "auto", "enumerated": "enumerate", "quantified": "auto"}
ORDERS = tuple(permutations(ARMS))


def source(size: int, quantified: bool) -> str:
    keys = tuple("ABCDEFGHIJ"[:size])
    entries = {"A": "Ready", "C": "Busy"}
    literals = ", ".join(f"{key}: {entries.get(key, 'Closed')}" for key in reversed(keys))
    value = "if k == A then Ready else if k == C then Busy else Closed"
    initializer = (
        f"all k in Section: status[k] == ({value})" if quantified else f"status == {{{literals}}}"
    )
    return f"""model MapInitialization {{
  enum Section {{ {", ".join(keys)} }}
  enum Status {{ Closed, Ready, Busy }}
  var status: TotalMap<Section, Status>
  init {{ {initializer} }}
  invariant StateMatches = all k in Section: status[k] == ({value})
  scenario Initial {{}}
  check StateMatches in Initial expect holds
}}
"""


def verify(
    report: dict[str, Any], revision: str, digest: str, size: int, arm: str, exit_code: int
) -> dict[str, str]:
    request = report["request"]
    if (
        report["schema"],
        report["engine"]["revision"],
        report["source_sha256"],
        report["status"],
        request["scenario"],
        request["property"],
        request["execution"],
        request["solver"],
        request["work_limit"],
    ) != (
        "model-workbench/check/v2",
        revision,
        digest,
        "checked",
        "Initial",
        "StateMatches",
        ARMS[arm],
        "exhaustive",
        str(WORK),
    ):
        raise ValueError("Map initialization report identifies a different check")
    result = report["result"]
    evidence = result["evidence"]
    stats = evidence["stats"]
    actual_work = int(stats["work"])
    execution = evidence["execution"]
    selection = result["selection"]
    direct = arm != "enumerated"
    if (
        evidence["kind"] != "exhaustive"
        or result["source_sha256"] != digest
        or (selection["scenario"], selection["property"]) != ("Initial", "StateMatches")
        or (result["solver"]["requested"], result["solver"]["selected"])
        != ("exhaustive", "exhaustive")
        or result["work_limit"] != str(WORK)
        or execution["direct_initialization"] is not direct
        or execution["mode"] != ARMS[arm]
        or execution.get("initialization_fallback") != (None if direct else "requested_enumeration")
        or any(str(int(value)) != value or int(value) < 0 for value in stats.values())
        or int(stats["structural_work"]) + int(stats["transition_work"]) != actual_work
        or not 0 < actual_work <= WORK
    ):
        raise ValueError("Map initialization report has inconsistent execution evidence")
    if arm == "enumerated" and size == 10:
        if (result["verdict"], exit_code, actual_work) != ("cutoff", 3, WORK):
            raise ValueError("The ten-key enumeration cutoff changed")
    elif (result["verdict"], exit_code, stats["states"], stats["named_edges"]) != (
        "holds",
        0,
        "1",
        "0",
    ):
        raise ValueError("Equivalent map initializers must exhaust one state with zero edges")
    return {
        "verdict": str(result["verdict"]),
        **{str(key): str(value) for key, value in stats.items()},
    }


def benchmark(binary: Path, revision: str, output: Path, repeat: int) -> None:
    cpus = os.sched_getaffinity(0)
    cpu = min(cpus)
    os.sched_setaffinity(0, {cpu})
    try:
        benchmark_on_cpu(binary, revision, output, repeat, cpu)
    finally:
        os.sched_setaffinity(0, cpus)


def benchmark_on_cpu(binary: Path, revision: str, output: Path, repeat: int, cpu: int) -> None:
    with binary.open("rb") as stream:
        binary_sha = hashlib.file_digest(stream, "sha256").hexdigest()
    with (output / "trials.jsonl").open("x") as trials:
        for size in SIZES:
            folder = output / str(size)
            folder.mkdir()
            literal = folder / "literal.model"
            quantified = folder / "quantified.model"
            sources = {
                literal: source(size, False).encode(),
                quantified: source(size, True).encode(),
            }
            digests = {
                model: hashlib.sha256(contents).hexdigest() for model, contents in sources.items()
            }
            for model, contents in sources.items():
                model.write_bytes(contents)
            semantic: dict[str, dict[str, str]] = {}
            for trial in range(repeat):
                for arm in ORDERS[trial % len(ORDERS)]:
                    model = quantified if arm == "quantified" else literal
                    digest = digests[model]
                    report_path = folder / f"{trial:02d}-{arm}.json"
                    command = [
                        str(binary),
                        "check",
                        str(model),
                        "--scenario",
                        "Initial",
                        "--property",
                        "StateMatches",
                        "--solver",
                        "exhaustive",
                        "--execution",
                        ARMS[arm],
                        "--work-limit",
                        str(WORK),
                        "--json",
                    ]
                    measurement = RUN_PROCESS(
                        command, ROOT, report_path, report_path.with_suffix(".stderr"), 10, 786432
                    )
                    trials.write(
                        json.dumps(
                            {
                                "size": size,
                                "trial": trial,
                                "arm": arm,
                                "source_sha256": digest,
                                "measurement": asdict(measurement),
                                "command": command,
                            }
                        )
                        + "\n"
                    )
                    if measurement.limit is not None or report_path.stat().st_size > 1_048_576:
                        raise ValueError(f"{size}/{arm}: incomplete measurement")
                    report = json.loads(report_path.read_bytes())
                    observed = verify(report, revision, digest, size, arm, measurement.exit_code)
                    if semantic.setdefault(arm, observed) != observed:
                        raise ValueError(
                            f"{size}/{arm}: semantic counters changed across repetitions"
                        )

            if any(
                hashlib.sha256(model.read_bytes()).hexdigest() != digest
                for model, digest in digests.items()
            ):
                raise ValueError(f"{size}: generated source changed during the campaign")

    with binary.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != binary_sha:
            raise ValueError("Measured executable changed during the campaign")
    (output / "complete.json").write_text(
        json.dumps(
            {
                "revision": revision,
                "binary_sha256": binary_sha,
                "cpu": cpu,
                "machine": platform.machine(),
                "trials_per_arm": repeat,
                "rss_basis": "sampled_child_high_water_and_wait4_upper_bound",
            }
        )
        + "\n"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("revision")
    parser.add_argument("output", type=Path)
    parser.add_argument("--repeat", type=int, choices=range(6, 61, 6), default=30)
    args = parser.parse_args()
    benchmark(args.binary.resolve(strict=True), args.revision, args.output.resolve(), args.repeat)


if __name__ == "__main__":
    main()

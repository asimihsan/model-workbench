"""Measure fixed authorization settings and behavioral search in separate cohorts."""

import argparse
import hashlib
import json
import os
import re
import resource
import statistics
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any


@dataclass(frozen=True)
class Case:
    workload: str
    legal_settings: int
    generation: str = "auto"
    witness: bool = False
    representatives: int | None = None


CASES = (
    Case("roles-baseline", 4),
    Case("roles-sparse-admission", 4),
    Case("roles-dense-admission", 1024),
    Case("roles-pinned", 1),
    Case("roles-joinable", 64),
    Case("roles-early", 1, witness=True),
    Case("roles-late", 1, witness=True),
    Case("roles-admission-only", 4, "generic"),
    Case("roles-dense-admission-only", 1024, "generic"),
    Case("roles-dense-admission-only", 1024, "projected", representatives=4),
)
MATCHED_LIMIT = 20_000


def identity(binary: Path, revision: str, allocator: str, phase_events: bool) -> dict[str, Any]:
    data = json.loads(subprocess.check_output([binary, "identity"], timeout=30))
    if (
        data["build_revision"] != revision
        or data["build_profile"] != "release"
        or data["allocator"] != allocator
        or data["phase_events"] is not phase_events
    ):
        raise ValueError(f"Unexpected build identity for {binary}")
    with binary.open("rb") as handle:
        if hashlib.file_digest(handle, "sha256").hexdigest() != data["binary_sha256"]:
            raise ValueError(f"Unexpected binary hash for {binary}")
    return data


def sample(
    binary: Path,
    case: Case,
    repeat: int,
    work: int | None = None,
    heap: Path | None = None,
) -> dict[str, Any]:
    words: list[str | Path] = [
        sys.executable,
        "-I",
        "-B",
        __file__,
        "--measure-child",
        binary,
        "sample",
        case.workload,
        "--repeat",
        str(repeat),
        "--generation",
        case.generation,
    ]
    if work is not None:
        words.extend(["--work-limit", str(work)])
    if case.witness:
        words.append("--replay")
    environment = os.environ.copy()
    if heap is not None:
        environment["WORKBENCH_DHAT_PATH"] = str(heap)
    output = subprocess.run(words, env=environment, capture_output=True, check=True, timeout=130)
    row = json.loads(output.stdout)
    data = row["query"]
    if (
        data["workload"] != case.workload
        or data["requested_options"]["generation"] != case.generation
        or int(data["iterations"]) != repeat
        or int(data["semantic"]["instances"]) > case.legal_settings
        or (work is not None and int(data["work_limit"]) != work)
    ):
        raise ValueError(f"Unexpected result for {case}")
    if data["verdict"] != "Cutoff" and case.witness and not (data["replay"] or {}).get("valid"):
        raise ValueError(f"Expected a replayed witness for {case}")
    if data["verdict"] != "Cutoff" and (
        int(data["semantic"]["instances"]) != (case.representatives or case.legal_settings)
        or data["coverage"] != ("Projected" if case.representatives else "Labeled")
    ):
        raise ValueError(f"Unexpected completed coverage for {case}")
    if heap is not None and heap.stat().st_size == 0:
        raise ValueError(f"Missing allocation profile for {case}")
    if heap is not None:
        allocation = json.loads(heap.read_text())
        if (
            allocation["dhatFileVersion"] != 2
            or allocation["mode"] != "rust-heap"
            or allocation["pid"] != int(data["pid"])
            or not allocation["pps"]
        ):
            raise ValueError(f"Unexpected allocation profile for {case}")
        row["allocation"] = {
            label: sum(point[key] for point in allocation["pps"])
            for label, key in (
                ("allocated_bytes", "tb"),
                ("allocations", "tbk"),
                ("bytes_at_heap_peak", "gb"),
            )
        }
    row["legal_settings"] = case.legal_settings
    return row


def measure_child(command: list[str]) -> None:
    # Each worker launches exactly one lab process. The children's RSS
    # is cumulative in a Python process and must never carry over trials.
    if sys.platform != "linux" or not command:
        raise ValueError("The fresh-process measurement requires Linux and a lab command")
    start = time.perf_counter()
    output = subprocess.run(command, capture_output=True, check=True, timeout=120)
    wall = time.perf_counter() - start
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    query = json.loads(output.stdout)
    peak = int(query.get("linux_vm_hwm_bytes", 0))
    if peak <= 0:
        raise ValueError("Missing lab process RSS high-water mark")
    print(
        json.dumps(
            {
                "query": query,
                "elapsed_seconds": wall,
                "user_cpu_seconds": usage.ru_utime,
                "system_cpu_seconds": usage.ru_stime,
                "peak_rss_bytes": peak,
                "peak_rss_basis": "linux_lab_process_vm_hwm_at_check_completion",
            }
        )
    )


def parity(row: dict[str, Any], reference: dict[str, Any]) -> None:
    query, baseline = row["query"], reference["query"]
    if any(query[key] != baseline[key] for key in ("model_sha256", "verdict", "semantic")):
        raise ValueError(f"Measurement build changed the result for {query['workload']}")


def label(case: Case) -> str:
    return f"{case.workload}-{case.generation}"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("timing", type=Path)
    parser.add_argument("phases", type=Path)
    parser.add_argument("heap", type=Path)
    parser.add_argument("revision")
    parser.add_argument("output", type=Path)
    parser.add_argument("--trials", type=int, default=30)
    args = parser.parse_args()
    if not 1 <= args.trials <= 30 or not re.fullmatch(r"[a-f0-9]{40}", args.revision):
        parser.error("Expected 1 to 30 trials and the full source revision")
    output = args.output.resolve()
    output.mkdir()
    binaries = {
        name: getattr(args, name).resolve(strict=True) for name in ("timing", "phases", "heap")
    }
    identities = {
        "timing": identity(binaries["timing"], args.revision, "system", False),
        "phases": identity(binaries["phases"], args.revision, "system", True),
        "heap": identity(binaries["heap"], args.revision, "dhat", True),
    }
    if len({arm["build_source_sha256"] for arm in identities.values()}) != 1:
        raise ValueError("Build arms differ in their source digest")
    run = {
        key: os.environ.get(key) for key in ("GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "GITHUB_REF")
    }
    if any(run.values()) and (
        any(not value for value in run.values())
        or run["GITHUB_REF"]
        not in {
            "refs/heads/validation/roadmap/worked-examples-and-authorization",
            "refs/heads/validation/roadmap/canonical-mise-specialized",
        }
        or os.environ.get("GITHUB_SHA") != args.revision
    ):
        raise ValueError("Unexpected Forgejo attempt identity")
    (output / "identity.json").write_text(
        json.dumps({"run": run, "binaries": identities}, indent=2) + "\n"
    )
    (output / "measurement-scopes.json").write_text(
        json.dumps(
            {
                "timing": "fresh process including preparation, pin setup when present, and requested replay",
                "prepared": "check samples on a prepared document with setup and replay outside the timed check",
                "phases": "instrumented process, including preparation, pin setup, one check and requested replay",
                "heap": "allocation-instrumented process, including preparation, pin setup, one check and requested replay",
            },
            indent=2,
        )
        + "\n"
    )
    reference: dict[str, dict[str, Any]] = {}
    timings: dict[str, list[float]] = {label(case): [] for case in CASES}
    prepared_medians: dict[str, float] = {}
    with (output / "samples.jsonl").open("x") as results:
        for trial in range(args.trials):
            offset = trial % len(CASES)
            order = CASES[offset:] + CASES[:offset]
            if trial % 2:
                order = order[::-1]
            for case in order:
                key = label(case)
                row = sample(binaries["timing"], case, 1)
                if row["query"]["verdict"] == "Cutoff":
                    raise ValueError(f"Completion workload reached a limit: {case}")
                parity(row, reference.setdefault(key, row))
                timings[key].append(row["elapsed_seconds"])
                print(
                    json.dumps({"mode": "timing", "trial": trial, **row}), file=results, flush=True
                )

        for first, second in [
            ("roles-dense-admission-auto", "roles-pinned-auto"),
            ("roles-sparse-admission-auto", "roles-admission-only-generic"),
            ("roles-dense-admission-auto", "roles-dense-admission-only-generic"),
            ("roles-early-auto", "roles-late-auto"),
        ]:
            if (
                reference[first]["query"]["model_sha256"]
                != reference[second]["query"]["model_sha256"]
            ):
                raise ValueError(f"Measured control source differs for {first} and {second}")

        for case in CASES:
            key = label(case)
            limited = sample(binaries["timing"], case, 1, work=MATCHED_LIMIT)
            print(json.dumps({"mode": "matched-limit", **limited}), file=results, flush=True)
            warm = sample(binaries["timing"], case, 12)
            parity(warm, reference[key])
            prepared_medians[key] = warm["query"]["median_ms"]
            print(json.dumps({"mode": "prepared", **warm}), file=results, flush=True)
            for mode in ("phases", "heap"):
                raw_heap = output / f"{key}.dhat.json" if mode == "heap" else None
                row = sample(binaries[mode], case, 1, heap=raw_heap)
                parity(row, reference[key])
                phases = row["query"]["phase_events"]
                required = {"Generation", "Instance"}
                if "admission-only" not in case.workload:
                    required.update(("Initialization", "Successors"))
                if case.witness:
                    required.add("Replay")
                if (
                    not phases["enabled"]
                    or not phases["balanced"]
                    or phases["errors"]
                    or not required <= phases["phases"].keys()
                ):
                    raise ValueError(f"Incomplete phase evidence for {case}")
                row["generation_exclusive_ns"] = phases["phases"]["Generation"]["exclusive_ns"]
                print(json.dumps({"mode": mode, **row}), file=results, flush=True)

    summary = {
        key: {
            "samples": len(times),
            "median_seconds": statistics.median(times),
            "p95_seconds": sorted(times)[(len(times) * 95 + 99) // 100 - 1],
            "prepared_check_median_ms": prepared_medians[key],
        }
        for key, times in timings.items()
    }
    (output / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(f"Measured {len(CASES)} public authorization workload cohorts at {args.revision}")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--measure-child"]:
        measure_child(sys.argv[2:])
    else:
        main()

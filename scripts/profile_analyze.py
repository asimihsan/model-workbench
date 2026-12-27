#!/usr/bin/env python3
"""Analyze retained native CPU samples with the captured binary/symbol identity.

The Instruments recipe and address resolver originate in constraint-solver.
Raw samples remain the authority; no guessed ASLR offset is used.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Any, NotRequired, TypedDict

from profile_gperftools import CPU_PROFILE, resolve

ROOT = Path(__file__).resolve().parent.parent
LINUX_PERF_WEIGHT_UNITS = {
    "cpu-clock:u": "cpu_clock_event_period",
    "task-clock:u": "task_clock_event_period",
    "cycles:u": "cycles",
}
type ProfileManifest = dict[str, Any]


class CpuAnalysis(TypedDict):
    total_weight: int
    workbench_stack_weight: int
    attribution: str
    timing_authority: bool
    protocol: str
    sample_weight: str
    schema: str | None
    weighted_stack_rows: int | None
    perf_periods: NotRequired[dict[str, str | int]]
    gperftools_period_us: NotRequired[int]


def digest(path: Path) -> str:
    state = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            state.update(chunk)
    return state.hexdigest()


def tree_digest(path: Path) -> str:
    state = hashlib.sha256()
    for file in sorted(p for p in path.rglob("*") if p.is_file()):
        state.update(str(file.relative_to(path)).encode())
        state.update(b"\0")
        state.update(bytes.fromhex(digest(file)))
    return state.hexdigest()


def execute(
    command: list[str], *, output: Path | None = None, input_path: Path | None = None
) -> None:
    with (
        output.open("wb") if output else open("/dev/null", "wb") as stdout,
        input_path.open("rb") if input_path else open("/dev/null", "rb") as stdin,
    ):
        result = subprocess.run(
            command,
            stdin=stdin,
            stdout=stdout,
            stderr=subprocess.PIPE,
            timeout=180,
            check=False,
        )
    if result.returncode:
        raise RuntimeError(
            f"analysis command failed ({result.returncode}): {command[0]}: {result.stderr.decode(errors='replace')}"
        )


def uuid(path: Path) -> str:
    result: subprocess.CompletedProcess[str] = subprocess.run(
        ["xcrun", "dwarfdump", "--uuid", str(path)],
        capture_output=True,
        text=True,
        timeout=30,
        check=True,
    )
    match = re.search(r"UUID:\s+(\S+)", result.stdout)
    if not match:
        raise ValueError(f"no UUID for {path}")
    value = match.group(1)
    if not isinstance(value, str):
        raise TypeError(f"invalid UUID for {path}")
    return value.lower()


def verify_identity(out: Path, manifest: ProfileManifest) -> None:
    binary = out / "profiled-binary"
    if digest(binary) != manifest["binary_sha256"]:
        raise ValueError("captured binary hash changed; refusing analysis")
    if manifest["platform"] == "Darwin":
        dsym = out / "profiled-binary.dSYM"
        if tree_digest(dsym) != manifest["symbols_sha256"]:
            raise ValueError("captured dSYM content hash changed")
        if uuid(binary) != uuid(dsym) or uuid(binary) != manifest["binary_uuid"]:
            raise ValueError("binary/dSYM/capture UUID mismatch")


def verify_recorded_inputs(out: Path, manifest: ProfileManifest) -> None:
    if manifest.get("cpu_backend") == "sample":
        names = ["sample.txt"]
    elif manifest.get("cpu_backend") == "gperftools":
        names = [CPU_PROFILE]
    elif manifest["platform"] == "Linux":
        names = ["perf.data"]
    else:
        names = [name for name in manifest.get("artifacts", {}) if name.startswith("cpu.trace/")]
    if not names:
        raise ValueError("capture has no hashed raw samples")
    for name in names:
        if Path(name).is_absolute() or ".." in Path(name).parts:
            raise ValueError("invalid recorded artifact path")
        recorded = manifest.get("artifacts", {}).get(name)
        if not recorded or digest(out / name) != recorded["sha256"]:
            raise ValueError(f"recorded profiler input changed or missing: {name}")


def summarize_perf_periods(path: Path, event: str) -> dict[str, str | int]:
    sample_count = 0
    period_sum = 0
    with path.open() as source:
        for line in source:
            if not line.strip():
                continue
            match = re.fullmatch(r"\s*([0-9]+)\s+(\S+):\s*", line)
            if not match or int(match[1]) == 0:
                raise ValueError(f"invalid period row for Linux perf event {event!r}")
            if match[2] != event:
                raise ValueError(
                    f"unexpected Linux perf event {match[2]!r}; expected {event!r}. "
                    "Mixed or PMU-qualified event streams are unsupported."
                )
            sample_count += 1
            period_sum += int(match[1])
    if not sample_count:
        raise ValueError("Linux perf has no raw event samples")
    return {
        "event": event,
        "sample_count": sample_count,
        "period_sum": period_sum,
        "unit": LINUX_PERF_WEIGHT_UNITS[event],
    }


def analyze(out: Path, manifest: ProfileManifest) -> CpuAnalysis:
    verify_identity(out, manifest)
    folded = out / "stacks.folded"
    weight_unit = "profiler_sample_weight"
    schema = None
    rows = None
    perf_periods = None
    gperftools_period_us = None
    gperftools_sample_count = None
    if manifest["platform"] == "Darwin" and manifest.get("cpu_backend") == "sample":
        weight_unit = "thread_stack_observations"
        sample = out / "sample.txt"
        text = sample.read_text()
        expected_uuid = manifest["binary_uuid"].upper()
        if not any(
            "+profiled-binary" in line and f"<{expected_uuid}>" in line.upper()
            for line in text.splitlines()
        ):
            raise ValueError("sample image UUID does not match the captured binary")
        raw_folded = out / "stacks.raw"
        execute(
            [sys.executable, str(ROOT / "scripts/profile_sample.py"), str(sample), str(raw_folded)]
        )
        execute(["rustfilt"], output=folded, input_path=raw_folded)
    elif manifest["platform"] == "Darwin":
        raw, symbolicated = out / "cpu.trace", out / "cpu-symbolicated.trace"
        if not symbolicated.exists():
            execute(
                [
                    "xcrun",
                    "xctrace",
                    "symbolicate",
                    "--input",
                    str(raw),
                    "--output",
                    str(symbolicated),
                    "--dsym",
                    str(out / "profiled-binary.dSYM"),
                ]
            )
        schema = "cpu-profile" if manifest.get("cpu_template") == "CPU Profiler" else "time-profile"
        xml = out / f"{schema}.xml"
        execute(
            [
                "xcrun",
                "xctrace",
                "export",
                "--input",
                str(symbolicated),
                "--xpath",
                f'/trace-toc/run[@number="1"]/data/table[@schema="{schema}"]',
            ],
            output=xml,
        )
        raw_folded, resolved = out / "stacks.raw", out / "stacks.resolved"
        if schema == "cpu-profile":
            from profile_instruments import collapse

            stacks, rows = collapse(xml)
            raw_folded.write_text(
                "".join(f"{stack} {weight}\n" for stack, weight in sorted(stacks.items()))
            )
            execute(
                [
                    sys.executable,
                    str(ROOT / "scripts/profile_resolve_addresses.py"),
                    str(xml),
                    str(raw_folded),
                    str(resolved),
                ]
            )
            execute(["rustfilt"], output=folded, input_path=resolved)
            weight_unit = "cycles"
        else:
            execute(["inferno-collapse-xctrace", str(xml)], output=raw_folded)
            execute(
                [
                    sys.executable,
                    str(ROOT / "scripts/profile_resolve_addresses.py"),
                    str(xml),
                    str(raw_folded),
                    str(resolved),
                ]
            )
            execute(["rustfilt"], output=folded, input_path=resolved)
    elif manifest["platform"] == "Linux" and manifest.get("cpu_backend") == "gperftools":
        identity = manifest.get("gperftools")
        if not isinstance(identity, dict):
            raise ValueError("gperftools capture metadata is missing")
        mapped_binary, page_size = identity.get("mapped_binary"), identity.get("page_size")
        if not isinstance(mapped_binary, str) or not isinstance(page_size, int):
            raise ValueError("gperftools captured map identity is invalid")
        stacks, gperftools_period_us = resolve(
            out / "profiled-binary", mapped_binary, page_size, out / CPU_PROFILE
        )
        gperftools_sample_count = stacks.total()
        raw_folded = out / "stacks.raw"
        raw_folded.write_text(
            "".join(f"{stack} {count}\n" for stack, count in sorted(stacks.items()))
        )
        execute(["rustfilt"], output=folded, input_path=raw_folded)
        weight_unit = "process_cpu_timer_samples"
    elif manifest["platform"] == "Linux":
        script_command = ["perf", "script", "-i", str(out / "perf.data")]
        if "perf_event" in manifest:
            event = manifest["perf_event"]
            if not isinstance(event, str) or event not in LINUX_PERF_WEIGHT_UNITS:
                raise ValueError(f"unknown recorded Linux perf event: {event!r}")
            periods_path = out / "perf-periods.txt"
            execute([*script_command, "-F", "period,event", "-G"], output=periods_path)
            perf_periods = summarize_perf_periods(periods_path, event)
            weight_unit = "perf_samples"
            script_command += ["-F", "-period"]
        else:
            # Captures made before event metadata used cpu-clock.
            weight_unit = "cpu_clock_event_period"
        script = out / "perf-script.txt"
        execute(script_command, output=script)
        raw_folded = out / "stacks.raw"
        execute(["inferno-collapse-perf", str(script)], output=raw_folded)
        execute(["rustfilt"], output=folded, input_path=raw_folded)
        execute(
            ["perf", "report", "--stdio", "--no-children", "-i", str(out / "perf.data")],
            output=out / "perf-report.txt",
        )
    else:
        raise ValueError("CPU analysis supports Darwin/Linux")
    text = folded.read_text()
    samples = 0
    attributable = 0
    for line in text.splitlines():
        stack, _, count = line.rpartition(" ")
        if count.isdigit():
            samples += int(count)
            if "model_workbench" in stack:
                attributable += int(count)
    if not samples or not attributable:
        raise ValueError("CPU capture has no attributable Workbench samples; evidence incomplete")
    if gperftools_sample_count is not None and samples != gperftools_sample_count:
        raise ValueError("folded stacks do not account for the raw gperftools sample count")
    if perf_periods is not None and samples != perf_periods["sample_count"]:
        raise ValueError("folded stacks do not account for the raw Linux perf sample count")
    execute(
        [
            "inferno-flamegraph",
            "--title",
            f"Model Workbench CPU ({weight_unit})",
            "--countname",
            weight_unit,
            str(folded),
        ],
        output=out / "flamegraph.svg",
    )
    execute(
        [sys.executable, str(ROOT / "scripts/profile_collapse_top.py"), str(folded)],
        output=out / "top-functions.txt",
    )
    result: CpuAnalysis = {
        "total_weight": samples,
        "workbench_stack_weight": attributable,
        "attribution": "symbolized_sample_stacks",
        "timing_authority": False,
        "protocol": manifest.get("cpu_backend", "perf"),
        "sample_weight": "thread_stack_observations"
        if manifest.get("cpu_backend") == "sample"
        else weight_unit,
        "schema": schema,
        "weighted_stack_rows": rows,
    }
    if perf_periods is not None:
        result["perf_periods"] = perf_periods
    if gperftools_period_us is not None:
        result["gperftools_period_us"] = gperftools_period_us
    (out / "analysis.json").write_text(json.dumps(result, indent=2) + "\n")
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    out = args.directory.resolve()
    try:
        manifest = json.loads((out / "manifest.json").read_text())
        if not isinstance(manifest, dict) or manifest.get("kind") != "cpu":
            raise ValueError("CPU analysis requires a CPU capture manifest")
    except (OSError, ValueError) as error:
        print(f"invalid profile manifest: {error}", file=sys.stderr)
        return 2
    try:
        verify_identity(out, manifest)
        verify_recorded_inputs(out, manifest)
        result = analyze(out, manifest)
    except (OSError, ValueError, RuntimeError, KeyError, subprocess.SubprocessError) as error:
        manifest.update(status="failed", completeness="partial", last_analysis_error=str(error))
        (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
        print(f"profile analysis incomplete: {error}", file=sys.stderr)
        return 2
    manifest["analysis"] = result
    manifest["last_analysis_producer_sha256"] = {
        path.name: digest(path) for path in sorted((ROOT / "scripts").glob("profile_*.py"))
    }
    for name in [
        "stacks.folded",
        "stacks.raw",
        "stacks.resolved",
        "time-profile.xml",
        "cpu-profile.xml",
        "flamegraph.svg",
        "top-functions.txt",
        "analysis.json",
        "perf-report.txt",
        "perf-script.txt",
        "perf-periods.txt",
    ]:
        path = out / name
        if path.is_file():
            manifest.setdefault("artifacts", {})[name] = {
                "bytes": path.stat().st_size,
                "sha256": digest(path),
            }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps(result))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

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

ROOT = Path(__file__).resolve().parent.parent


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
    result = subprocess.run(
        ["xcrun", "dwarfdump", "--uuid", str(path)],
        capture_output=True,
        text=True,
        timeout=30,
        check=True,
    )
    match = re.search(r"UUID:\s+(\S+)", result.stdout)
    if not match:
        raise ValueError(f"no UUID for {path}")
    return match[1].lower()


def verify_identity(out: Path, manifest: dict) -> None:
    binary = out / "profiled-binary"
    if digest(binary) != manifest["binary_sha256"]:
        raise ValueError("captured binary hash changed; refusing analysis")
    if manifest["platform"] == "Darwin":
        dsym = out / "profiled-binary.dSYM"
        if tree_digest(dsym) != manifest["symbols_sha256"]:
            raise ValueError("captured dSYM content hash changed")
        if uuid(binary) != uuid(dsym) or uuid(binary) != manifest["binary_uuid"]:
            raise ValueError("binary/dSYM/capture UUID mismatch")


def verify_recorded_inputs(out: Path, manifest: dict) -> None:
    if manifest.get("cpu_backend") == "sample":
        names = ["sample.txt"]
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


def analyze(out: Path, manifest: dict) -> dict:
    verify_identity(out, manifest)
    folded = out / "stacks.folded"
    weight_unit = "profiler_sample_weight"
    schema = None
    rows = None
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
    elif manifest["platform"] == "Linux":
        # The capture task selects cpu-clock; inferno sums event periods.
        weight_unit = "cpu_clock_event_period"
        script = out / "perf-script.txt"
        execute(["perf", "script", "-i", str(out / "perf.data")], output=script)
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
    result = {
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

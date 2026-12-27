#!/usr/bin/env python3
"""Capture one exact native lab binary, retaining complete or partial evidence.

CPU capture follows constraint-solver's identity-bound Instruments workflow;
Linux heap checkpoints adapt SheepText's jemalloc profiling recipe. No remote
execution, upload, credential access, or runner mutation occurs here.
"""

from __future__ import annotations

import argparse
import gzip
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.dont_write_bytecode = True

from cargo_binary import binary_path
from profile_analyze import (
    LINUX_PERF_WEIGHT_UNITS,
    ProfileManifest,
    analyze,
    digest,
    tree_digest,
    uuid,
)
from profile_gperftools import CPU_PROFILE_FREQUENCY, capture_environment, check_elf
from profile_heap_convert import convert_checkpoints
from profile_process import OwnedProcess

ROOT = Path(__file__).resolve().parent.parent


class UnsupportedCapture(ValueError):
    """A valid capture request unsupported by the current platform."""


def command(
    args: list[str],
    out: Path,
    name: str,
    env: dict[str, str] | None = None,
    timeout: int = 420,
    owned_binary: Path | None = None,
) -> int:
    with (
        (out / f"{name}.stdout.log").open("wb") as stdout,
        (out / f"{name}.stderr.log").open("wb") as stderr,
    ):
        process = subprocess.Popen(
            args, cwd=ROOT, env=env, stdout=stdout, stderr=stderr, start_new_session=True
        )
        with OwnedProcess(process, owned_binary) as owner:
            (out / f"{name}.pid").write_text(str(process.pid) + "\n")
            try:
                return owner.wait(timeout)
            except subprocess.TimeoutExpired:
                stderr.write(b"capture command timed out; evidence incomplete\n")
                return 124


def target_duration(duration: int, backend: str) -> int:
    # CLI limits sample recordings to 295s, preserving the native 300s cap.
    if backend == "sample" and not 1 <= duration <= 295:
        raise ValueError("sample duration must be 1..295 seconds to retain the 5s target buffer")
    return duration + 5 if backend == "sample" else duration


def tool_version(args: list[str]) -> str:
    try:
        result = subprocess.run(args, capture_output=True, text=True, timeout=15, check=False)
        text = (result.stdout or result.stderr).strip()[:1000]
        return text if result.returncode == 0 else f"unavailable (exit {result.returncode}): {text}"
    except (OSError, subprocess.SubprocessError) as error:
        return f"unavailable: {error}"


def retain_target_status(out: Path, manifest: ProfileManifest) -> None:
    """Keep target evidence even when the recorder failed before analysis."""
    path = out / "target.status"
    if not path.is_file():
        return
    try:
        value = int(path.read_text().strip())
        if not 0 <= value <= 255:
            raise ValueError("target status marker outside exit-code range")
    except (OSError, ValueError) as error:
        manifest["target_status_error"] = str(error)
        return
    manifest["target_exit"] = value
    manifest["target_status_source"] = "driver_terminal_marker"


def macos_preflight() -> dict[str, str | bool]:
    """Read authorization/tool state without changing it or assuming a cause."""
    return {
        "developer_tools_security_status": tool_version(["/usr/sbin/DevToolsSecurity", "-status"]),
        "selected_xcode": tool_version(["/usr/bin/xcode-select", "-p"]),
        "xctrace": tool_version(["xcrun", "xctrace", "version"]),
        "authorization_interpretation": "DevToolsSecurity controls repeated authorization prompts; disabled alone is not proof profiling is unavailable",
        "security_settings_changed_by_capture": False,
    }


def artifacts(out: Path) -> dict[str, dict[str, int | str]]:
    return {
        str(path.relative_to(out)): {"bytes": path.stat().st_size, "sha256": digest(path)}
        for path in sorted(out.rglob("*"))
        if path.is_file() and path.name != "manifest.json"
    }


def validate_jemalloc(out: Path) -> dict[str, object]:
    profiles = sorted((out / "heap").glob("*.pb.gz"))
    summaries = sorted((out / "heap").glob("*.json"))
    if not profiles or not summaries or len(profiles) > 10:
        raise ValueError("jemalloc bounded checkpoint profiles missing or excessive")
    counts = [json.loads(path.read_text()).get("stack_samples", 0) for path in summaries]
    if not any(count > 0 for count in counts):
        raise ValueError("jemalloc checkpoints have no allocation stack samples")
    attributed = sum(b"model_workbench" in gzip.decompress(path.read_bytes()) for path in profiles)
    if not attributed:
        raise ValueError("jemalloc checkpoints have no Workbench symbol attribution")
    rates = {json.loads(path.read_text()).get("sample_rate_log2") for path in summaries}
    if not all(isinstance(rate, int) and 12 <= rate <= 24 for rate in rates):
        raise ValueError("jemalloc checkpoints lack a supported sampling interval")
    return {
        "measurement": "sampled_in_use_heap",
        "checkpoints": len(profiles),
        "attributed_checkpoints": attributed,
        "sampling": {"sample_rate_log2": sorted(rates)},
    }


def capture(args: argparse.Namespace, out: Path, manifest: ProfileManifest) -> None:
    control_only = args.workload == "heap-control"
    if control_only and (
        args.kind != "jemalloc" or args.work_limit is not None or args.execution is not None
    ):
        raise ValueError(
            "heap-control requires jemalloc capture without execution/work-limit options"
        )
    if args.kind == "jemalloc" and platform.system() != "Linux":
        raise UnsupportedCapture("sampled jemalloc heap capture requires Linux")
    binary = out / "profiled-binary"
    shutil.copy2(args.binary, binary)
    manifest["binary_sha256"] = digest(binary)
    identity = subprocess.run(
        [str(binary), "identity"], cwd=ROOT, capture_output=True, text=True, timeout=30, check=True
    )
    current_identity = json.loads(identity.stdout)
    manifest["capture_identity"] = current_identity
    if args.identity_from:
        prior = json.loads(args.identity_from.read_text())
        if prior["binary_sha256"] != manifest["binary_sha256"]:
            raise ValueError("prior identity belongs to a different binary")
        manifest["identity"] = prior["identity"]
        manifest["identity_origin"] = "prior_capture_of_identical_binary"
    else:
        manifest["identity"] = current_identity
        manifest["identity_origin"] = "embedded_build_and_current_capture"
    env = os.environ.copy()
    env["WORKBENCH_TARGET_STATUS"] = str(out / "target.status")
    target = (
        [str(binary), "heap-control"]
        if control_only
        else [str(binary), "sample", args.workload, "--repeat", "1"]
    )
    if args.work_limit is not None:
        target += ["--work-limit", str(args.work_limit)]
    if args.execution is not None:
        target += ["--execution", args.execution]
    if args.kind == "cpu":
        target += [
            "--duration",
            str(target_duration(args.duration, args.cpu_backend)),
            "--prepare-each",
        ]
    manifest["target_command"] = target
    manifest["settings"] = {
        "duration_seconds": args.duration if args.kind == "cpu" else 0,
        "preparation_included": True,
        "os_cold_cache_claim": False,
    }
    if args.kind == "cpu":
        if platform.system() == "Darwin":
            manifest["preflight"] = macos_preflight()
            source_dsym = Path(str(args.binary) + ".dSYM")
            dsym = Path(str(binary) + ".dSYM")
            shutil.copytree(source_dsym, dsym)
            manifest["binary_uuid"] = uuid(binary)
            if manifest["binary_uuid"] != uuid(dsym):
                raise ValueError("profiling binary and dSYM UUID do not match")
            manifest["symbols_sha256"] = tree_digest(dsym)
            manifest["cpu_backend"] = args.cpu_backend
            manifest["cpu_template"] = args.cpu_template
            manifest["tools"] = {
                "xctrace": tool_version(["xcrun", "xctrace", "version"]),
                "rustfilt": tool_version(["rustfilt", "--version"]),
                "inferno": tool_version(["inferno-flamegraph", "--version"]),
            }
            invocation = [
                "xcrun",
                "xctrace",
                "record",
                "--no-prompt",
                "--template",
                args.cpu_template,
                "--output",
                str(out / "cpu.trace"),
                "--time-limit",
                f"{args.duration + 15}s",
                "--target-stdout",
                str(out / "receipt.json"),
                "--env",
                f"WORKBENCH_TARGET_STATUS={out / 'target.status'}",
                "--launch",
                "--",
                *target,
            ]
        elif args.cpu_backend == "gperftools":
            lib = args.gperftools_lib
            if platform.system() != "Linux" or platform.machine() != "x86_64":
                raise UnsupportedCapture("gperftools analysis requires x86-64 Linux")
            if not lib.is_file():
                raise UnsupportedCapture("gperftools profiler library is missing")
            check_elf(binary)
            check_elf(lib)
            manifest["cpu_backend"] = "gperftools"
            manifest["gperftools"] = {
                "library": str(lib),
                "library_sha256": digest(lib),
                "mapped_binary": str(binary),
                "page_size": os.sysconf("SC_PAGE_SIZE"),
                "timer": "process_cpu",
                "frequency_hz": CPU_PROFILE_FREQUENCY,
            }
            env = capture_environment(env, lib, out)
            manifest["capture_process_role"] = "profiled_target"
            invocation = target
        elif platform.system() == "Linux":
            event = args.perf_event or "cpu-clock:u"
            frequency = 99
            manifest["cpu_backend"] = "perf"
            manifest["perf_event"] = event
            manifest["settings"]["perf_frequency_hz"] = frequency
            manifest["tools"] = {
                "perf": tool_version(["perf", "version"]),
                "rustfilt": tool_version(["rustfilt", "--version"]),
            }
            invocation = [
                "perf",
                "record",
                "--per-thread",
                "--user-callchains",
                "-e",
                event,
                "-F",
                str(frequency),
                "--call-graph",
                "fp",
                "-o",
                str(out / "perf.data"),
                "--",
                *target,
            ]
        else:
            raise ValueError("CPU profiling requires macOS Instruments or a Linux CPU backend")
        if platform.system() == "Darwin" and args.cpu_backend == "sample":
            manifest["tools"]["sample"] = tool_version(["/usr/bin/sample", "-h"])
            with (
                (out / "receipt.json").open("wb") as stdout,
                (out / "target.stderr.log").open("wb") as stderr,
            ):
                process = subprocess.Popen(
                    target, cwd=ROOT, env=env, stdout=stdout, stderr=stderr, start_new_session=True
                )
                manifest["target_pid"] = process.pid
                with OwnedProcess(process, binary) as owner:
                    time.sleep(0.2)
                    manifest["profiler_exit"] = command(
                        [
                            "/usr/bin/sample",
                            str(process.pid),
                            str(args.duration),
                            "1",
                            "-file",
                            str(out / "sample.txt"),
                        ],
                        out,
                        "capture",
                        timeout=args.duration + 30,
                    )
                    manifest["target_exit"] = owner.wait(timeout=args.duration + 30)
        else:
            manifest["profiler_exit"] = command(
                invocation, out, "capture", env, timeout=args.duration + 90, owned_binary=binary
            )
        if platform.system() == "Linux" and (out / "capture.stdout.log").exists():
            shutil.copyfile(out / "capture.stdout.log", out / "receipt.json")
        if manifest["profiler_exit"]:
            raise RuntimeError(f"CPU profiler failed with status {manifest['profiler_exit']}")
    else:
        expected_allocator = "dhat" if args.kind == "mem" else "jemalloc"
        if manifest["identity"]["allocator"] != expected_allocator:
            raise ValueError(
                f"{args.kind} needs a {expected_allocator} build; normal binary supplied"
            )
        if args.kind == "mem":
            env["WORKBENCH_DHAT_PATH"] = str(out / "dhat-heap.json")
            manifest["tools"] = {
                "allocator": "dhat",
                "measurement": "allocation_traffic_and_peak_live_heap",
            }
        else:
            if platform.system() != "Linux":
                raise ValueError("sampled jemalloc profiles require Linux")
            env["WORKBENCH_JEMALLOC_DIR"] = str(out / "heap")
            sample_log2 = getattr(args, "heap_sample_log2", 17)
            env["MALLOC_CONF"] = (
                f"prof:true,prof_active:true,lg_prof_sample:{sample_log2},prof_gdump:false"
            )
            manifest["settings"]["malloc_conf"] = env["MALLOC_CONF"]
            manifest["tools"] = {"allocator": "jemalloc", "measurement": "sampled_in_use_heap"}
        manifest["profiler_exit"] = command(target, out, "capture", env, owned_binary=binary)
        shutil.copyfile(out / "capture.stdout.log", out / "receipt.json")
        if manifest["profiler_exit"]:
            raise RuntimeError(f"heap workload failed with status {manifest['profiler_exit']}")
    status = out / "target.status"
    manifest["target_exit"] = int(status.read_text().strip()) if status.exists() else None
    if manifest["target_exit"] != 0:
        raise ValueError("target terminal status was not retained as success")
    receipt = json.loads((out / "receipt.json").read_text())
    phase_events = receipt.get("phase_events", {})
    if not control_only and (
        not phase_events.get("enabled")
        or not phase_events.get("balanced")
        or phase_events.get("errors")
    ):
        raise ValueError("phase capture absent, unbalanced or failed")
    if control_only:
        if (
            receipt.get("control") != "no_work_between_checkpoints"
            or receipt.get("checkpoints") != 2
        ):
            raise ValueError("heap-control receipt does not prove its checkpoint pair")
        manifest["semantic"] = {
            "control": receipt["control"],
            "baseline_live_bytes": receipt["baseline_live_bytes"],
        }
        manifest["verdict"] = "control_completed"
    else:
        manifest["semantic"] = receipt["semantic"]
        manifest["verdict"] = receipt["verdict"]
    if args.kind == "cpu":
        # Persist identity before the analyzer checks the copied binary/symbols.
        (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
        manifest["analysis"] = analyze(out, manifest)
    elif args.kind == "mem":
        data = json.loads((out / "dhat-heap.json").read_text())
        if not data.get("pps") or len(data.get("ftbl", [])) < 2:
            raise ValueError("DHAT file lacks attributed allocation records")
        if not any("model_workbench" in frame for frame in data["ftbl"]):
            raise ValueError("DHAT file has no Workbench symbol attribution")
        summary = {
            "measurement": "allocation_traffic_and_peak_live_heap",
            "total_allocated_bytes": str(sum(point["tb"] for point in data["pps"])),
            "total_allocated_blocks": str(sum(point["tbk"] for point in data["pps"])),
            "bytes_at_global_peak": str(sum(point["gb"] for point in data["pps"])),
            "bytes_live_at_exit": str(sum(point["eb"] for point in data["pps"])),
            "allocation_program_points": len(data["pps"]),
            "symbol_frames": len(data["ftbl"]),
        }
        (out / "heap-summary.json").write_text(json.dumps(summary, indent=2) + "\n")
        manifest["analysis"] = summary
    else:
        # The target has exited. DWARF parsing and pprof conversion must happen
        # here, never inside the allocator-profiled workload process.
        convert_checkpoints(out, manifest["binary_sha256"])
        manifest["analysis"] = validate_jemalloc(out)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=["cpu", "mem", "jemalloc"])
    parser.add_argument("workload")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument(
        "--cpu-backend", choices=["xctrace", "sample", "gperftools"], default="xctrace"
    )
    parser.add_argument(
        "--gperftools-lib", type=Path, help="path to a trusted Linux libprofiler.so"
    )
    parser.add_argument("--cpu-template", default="CPU Profiler")
    parser.add_argument(
        "--perf-event",
        choices=LINUX_PERF_WEIGHT_UNITS,
        help="Linux CPU profiling event (default: cpu-clock:u)",
    )
    parser.add_argument("--identity-from", type=Path)
    parser.add_argument("--duration", type=int, default=30)
    parser.add_argument("--work-limit", type=int)
    parser.add_argument("--execution", choices=["auto", "enumerate"])
    parser.add_argument("--heap-sample-log2", type=int, default=17)
    args = parser.parse_args()
    if not 12 <= args.heap_sample_log2 <= 24:
        parser.error("heap-sample-log2 must be 12..24")
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", args.workload):
        parser.error("workload must be a registered lowercase identifier")
    if not 1 <= args.duration <= 300 or (
        args.work_limit is not None and not 0 <= args.work_limit <= 2**64 - 1
    ):
        parser.error("duration must be 1..300; work-limit must fit u64")
    if args.perf_event is not None and (args.kind != "cpu" or platform.system() != "Linux"):
        parser.error("--perf-event applies to Linux CPU capture")
    if args.cpu_backend == "gperftools":
        if args.kind != "cpu" or platform.system() != "Linux":
            parser.error("the gperftools backend requires Linux CPU capture")
        if args.gperftools_lib is None:
            parser.error("gperftools requires --gperftools-lib")
        if args.perf_event is not None:
            parser.error("--perf-event requires the Linux perf backend")
        args.gperftools_lib = args.gperftools_lib.resolve()
    elif args.gperftools_lib is not None:
        parser.error("--gperftools-lib requires --cpu-backend gperftools")
    if args.cpu_backend == "sample" and platform.system() != "Darwin":
        parser.error("the sample backend requires macOS")
    if args.cpu_backend == "sample" and args.duration > 295:
        parser.error("sample duration must be 1..295 seconds to retain the 5s target buffer")
    args.binary = (args.binary or binary_path("profiling")).resolve()
    out = (
        args.out
        or ROOT / "target/profile" / args.kind / f"{args.workload}-{time.time_ns()}-{os.getpid()}"
    ).resolve()
    out.mkdir(parents=True, exist_ok=False)
    manifest = {
        "producer_sha256": {
            path.name: digest(path) for path in sorted((ROOT / "scripts").glob("profile_*.py"))
        },
        "schema_version": 1,
        "kind": args.kind,
        "workload": args.workload,
        "platform": platform.system(),
        "architecture": platform.machine(),
        "status": "running",
        "completeness": "partial",
        "target_exit": None,
        "profiler_exit": None,
        "requested_binary": str(args.binary),
        "start_unix_ns": str(time.time_ns()),
    }
    error = None
    try:
        capture(args, out, manifest)
        manifest.update(status="passed", completeness="complete")
    except KeyboardInterrupt:
        error = "capture interrupted; owned processes terminated and reaped"
        manifest.update(status="cancelled", completeness="partial", error=error)
    except UnsupportedCapture as exception:
        error = str(exception)
        manifest.update(status="unavailable", completeness="unavailable", error=error)
    except (
        OSError,
        ValueError,
        RuntimeError,
        subprocess.SubprocessError,
        json.JSONDecodeError,
    ) as exception:
        error = str(exception)
        manifest.update(status="failed", completeness="partial", error=error)
    finally:
        retain_target_status(out, manifest)
        if (out / "capture.pid").exists():
            process_key = "target_pid" if args.cpu_backend == "gperftools" else "profiler_pid"
            manifest[process_key] = int((out / "capture.pid").read_text().strip())
        manifest["artifacts"] = artifacts(out)
        manifest["end_unix_ns"] = str(time.time_ns())
        (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(
        json.dumps(
            {
                "directory": str(out),
                "status": manifest["status"],
                "completeness": manifest["completeness"],
                "error": error,
            }
        )
    )
    return 0 if error is None else 2


if __name__ == "__main__":
    raise SystemExit(main())

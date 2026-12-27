"""Profile labeled and reduced safety workloads in fresh processes."""

import gzip
import hashlib
import json
import os
import signal
import subprocess
import sys
from collections.abc import Sequence
from contextlib import suppress
from pathlib import Path
from typing import TypedDict, cast

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "profile-ci"))
from collect_profile import bounded, heap_counts, profile_counts, time_counts
from profile_records import NativeSample

MODES = ("engine", "oracle", "shadow")
ARGS = ("--exact", "six_participant_shadow_profile", "--ignored", "--nocapture")
CALLGRIND_OPTIONS = (
    "--compress-strings=no",
    "--compress-pos=no",
    "--dump-line=yes",
    "--dump-instr=no",
    "--cache-sim=no",
    "--branch-sim=no",
)


class OrbitMeasurement(TypedDict):
    workload: dict[str, object]
    native: list[NativeSample]
    pids: dict[str, int]
    instructions: int
    binary_instructions: int
    heap: dict[str, int]


def sample(
    binary: Path, command: Sequence[str], mode: str, output: Path, study: str
) -> tuple[dict[str, object], int]:
    args, prefix = workload_args(study)
    env = {"HOME": str(output), "PATH": "/usr/bin:/bin", "LC_ALL": "C", "DEBUGINFOD_URLS": ""}
    env["WORKBENCH_W18_MODE"] = mode
    with subprocess.Popen(
        [*command, str(binary), *args],
        cwd=output,
        env=env,
        stdout=subprocess.PIPE,
        start_new_session=True,
    ) as child:
        try:
            stdout, _ = child.communicate(timeout=240)
        except subprocess.TimeoutExpired:
            with suppress(ProcessLookupError):
                os.killpg(child.pid, signal.SIGKILL)
            child.communicate()
            raise
        if child.returncode != 0 or len(stdout) > 8192:
            raise ValueError(
                f"profile workload failed in {mode}: {stdout.decode(errors='replace')}"
            )
        pid = child.pid
    prefixes = [line.split(prefix, 1)[1] for line in stdout.decode().splitlines() if prefix in line]
    if len(prefixes) != 1:
        raise ValueError(f"missing or ambiguous profile record in {mode}")
    record = json.loads(prefixes[0])
    if study in {"quotient", "lease"}:
        if study == "lease":
            states, named_edges = {"labeled": (768, 3584), "reduced": (75, 370)}[mode]
        else:
            states, named_edges = {"labeled": (1568, 7393), "reduced": (166, 784)}[mode]
        if (
            record["mode"] != mode
            or record["participants"] != 4
            or record["repeats"] != (16 if study == "lease" else 8)
            or record["outcome"] != "holds"
            or record["states"] != states
            or record["named_edges"] != named_edges
            or record["structural_work"] + record["transition_work"] != record["work"]
        ):
            raise ValueError(f"unexpected {study} workload in {mode}")
        return cast("dict[str, object]", record), pid
    if record["mode"] != mode or record["participants"] != 6:
        raise ValueError(f"unexpected workload in {mode}")
    if mode == "engine":
        if record["work_cap"] != 50_000_000 or not 0 < record["work"] <= record["work_cap"]:
            raise ValueError("engine exceeded its work budget")
        if record["outcome"] not in ("holds", "cutoff"):
            raise ValueError("unexpected engine outcome")
    elif record["outcome"] != "holds" or record["states"] != 50_816 or record["work"] is not None:
        raise ValueError("direct or shadow oracle count mismatch")
    if record["orbits"] != (553 if mode == "shadow" else None):
        raise ValueError("orbit count mismatch")
    return cast("dict[str, object]", record), pid


def workload_args(study: str) -> tuple[tuple[str, ...], str]:
    if study == "lease":
        return (
            ("--exact", "native_lease_orbit_profile", "--ignored", "--nocapture"),
            "W18_LEASE ",
        )
    if study == "quotient":
        return (
            ("--exact", "safety_orbits::native_safety_orbit_profile", "--ignored", "--nocapture"),
            "W18_QUOTIENT ",
        )
    return ARGS, "W18_SHADOW "


def measure(binary: Path, mode: str, output: Path, study: str) -> OrbitMeasurement:
    args, _ = workload_args(study)
    samples: list[NativeSample] = []
    expected: dict[str, object] | None = None
    time_file = output / "time.tsv"
    for _ in range(3):
        record, _ = sample(
            binary,
            ["/usr/bin/time", "-f", "%U\t%S\t%e\t%M", "-o", str(time_file)],
            mode,
            output,
            study,
        )
        if expected is not None and expected != record:
            raise ValueError("native comparison output changed between samples")
        expected = record
        samples.append(time_counts(bounded(time_file, 256)))
        time_file.unlink()

    assert expected is not None  # Three successful native samples precede profiling.
    pids: dict[str, int] = {}

    def capture(tool: str, options: tuple[str, ...]) -> tuple[Path, bytes]:
        path = output / f"{mode}.{tool}"
        command = [
            "/usr/bin/valgrind",
            f"--tool={tool}",
            "--vgdb=no",
            "--trace-children=no",
            "--error-exitcode=77",
            f"--{tool}-out-file={path}",
            *options,
        ]
        record, pids[tool] = sample(binary, command, mode, output, study)
        if record != expected:
            raise ValueError("profile comparison output differs from native")
        raw = bounded(path, 16 * 1024 * 1024)
        return path, raw

    callgrind_path, callgrind = capture("callgrind", CALLGRIND_OPTIONS)
    total, own = profile_counts(callgrind, binary, args, pids["callgrind"])
    callgrind_path.with_suffix(callgrind_path.suffix + ".gz").write_bytes(
        gzip.compress(callgrind, mtime=0)
    )
    callgrind_path.unlink()

    heap_path, raw_heap = capture("dhat", ("--mode=heap",))
    heap = heap_counts(raw_heap, " ".join((str(binary), *args)), pids["dhat"])
    heap_path.with_suffix(heap_path.suffix + ".gz").write_bytes(gzip.compress(raw_heap, mtime=0))
    heap_path.unlink()
    return {
        "workload": expected,
        "native": samples,
        "pids": pids,
        "instructions": total,
        "binary_instructions": sum(own.values()),
        "heap": heap,
    }


def main(binary: Path, output: Path, study: str) -> None:
    with binary.open("rb") as source:
        binary_sha = hashlib.file_digest(source, "sha256").hexdigest()
    models: dict[str, OrbitMeasurement] = {}
    receipt: dict[str, object] = {
        "revision": os.environ["GITHUB_SHA"],
        "source": os.environ["GITHUB_SHA"],
        "run": os.environ["GITHUB_RUN_ID"],
        "attempt": os.environ["GITHUB_RUN_ATTEMPT"],
        "binary": str(binary),
        "binary_sha256": binary_sha,
        "models": models,
    }
    for mode in ("labeled", "reduced") if study != "shadow" else MODES:
        models[mode] = measure(binary, mode, output, study)
    if study == "quotient":
        labeled, reduced = (models[mode] for mode in ("labeled", "reduced"))
        receipt["qualification"] = {
            "instructions": 100 * reduced["instructions"] <= 85 * labeled["instructions"],
            "peak_heap": 100 * reduced["heap"]["peak_live_bytes"]
            <= 110 * labeled["heap"]["peak_live_bytes"],
        }
    elif study == "shadow":
        labeled = models["oracle"]["workload"]
        for mode in ("engine", "shadow"):
            actual = models[mode]["workload"]
            if actual["outcome"] == "holds" and any(
                actual[k] != labeled[k] for k in ("states", "named_edges")
            ):
                raise ValueError(f"{mode} changed the labeled counts")
    payload = (json.dumps(receipt, indent=2, sort_keys=True) + "\n").encode()
    (output / "comparison.json").write_bytes(payload)
    print(f"WORKBENCH_W18_SHADOW_PROFILE {hashlib.sha256(payload).hexdigest()}")


if __name__ == "__main__":
    studies: dict[tuple[str, ...], str] = {
        (): "shadow",
        ("--quotient",): "quotient",
        ("--lease",): "lease",
    }
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), studies[tuple(sys.argv[3:])])

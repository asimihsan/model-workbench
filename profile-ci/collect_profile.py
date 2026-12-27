"""Collect standard-runner profiles for reviewed synthetic workloads."""

import argparse
import hashlib
import json
import math
import os
import re
import resource
import signal
import subprocess
import sys
import tempfile
from collections.abc import Mapping, Sequence
from contextlib import suppress
from pathlib import Path
from typing import Any, TypeGuard, cast

from callgrind_reader import Rejected, check, profile_counts
from profile_records import NativeSample, ReceiptIdentity, WorkloadSpec

SCHEMA = "p05-native-unprivileged-v1"
TIMEOUT = 90
FILE_LIMIT = 32 * 1024 * 1024
COMMON = ("--vgdb=no", "--trace-children=no", "--log-file=valgrind.%p")
CALLGRIND = (
    "--tool=callgrind",
    *COMMON,
    "--cache-sim=no",
    "--branch-sim=no",
    "--compress-strings=no",
    "--compress-pos=no",
    "--dump-line=yes",
    "--dump-instr=no",
    "--callgrind-out-file=callgrind.%p",
)
DHAT = ("--tool=dhat", *COMMON, "--mode=heap", "--dhat-out-file=dhat.%p")
METRICS = (
    "allocated_bytes",
    "allocation_count",
    "peak_live_bytes",
    "live_allocations_at_peak",
)
PROFILE_SPECS = {
    "rollback": "workload.json",
    "visited-state": "visited-state.json",
    "fairness-comparison": "fairness-comparison.json",
}


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def parse(data: bytes) -> object:
    def pairs(values: list[tuple[str, object]]) -> dict[str, object]:
        packet = dict(values)
        check(len(packet) == len(values), "duplicate-json-field")
        return packet

    return json.loads(data, object_pairs_hook=pairs)


def bounded(path: Path, limit: int = FILE_LIMIT) -> bytes:
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    check(len(data) <= limit, "capture-size")
    return data


def count(value: object) -> TypeGuard[int]:
    return type(value) is int and 0 <= value < 1 << 64


def heap_counts(data: bytes, binary: Path | str, pid: int) -> dict[str, int]:
    record = parse(data)
    if not isinstance(record, dict):
        raise Rejected("dhat-identity")
    check(
        record.get("dhatFileVersion") == 2
        and record.get("mode") == "heap"
        and record.get("cmd") == str(binary)
        and record.get("pid") == pid,
        "dhat-identity",
    )
    points, frames = record.get("pps"), record.get("ftbl")
    if not (
        isinstance(points, list)
        and bool(points)
        and isinstance(frames, list)
        and bool(frames)
        and all(isinstance(value, str) for value in frames)
        and count(record.get("tg"))
        and count(record.get("te"))
        and record["tg"] <= record["te"]
    ):
        raise Rejected("dhat-format")
    keys = ("tb", "tbk", "gb", "gbk")
    for point in points:
        check(
            isinstance(point, dict)
            and all(count(point.get(key)) for key in keys)
            and point["gb"] <= point["tb"]
            and point["gbk"] <= point["tbk"]
            and isinstance(point.get("fs"), list)
            and bool(point["fs"])
            and all(count(value) and value < len(frames) for value in point["fs"]),
            "dhat-point",
        )
    values = [sum(point[key] for point in points) for key in keys]
    check(all(count(value) and value > 0 for value in values), "dhat-empty")
    return dict(zip(METRICS, values, strict=True))


def time_counts(payload: bytes) -> NativeSample:
    user, system, elapsed, memory = payload.decode("ascii").strip().split("\t")
    seconds = [float(value) for value in (user, system, elapsed)]
    check(
        all(math.isfinite(value) and 0 <= value <= TIMEOUT * 4 for value in seconds)
        and count(int(memory))
        and int(memory) > 0,
        "native-timing",
    )
    return {
        "user_cpu_s": seconds[0],
        "system_cpu_s": seconds[1],
        "elapsed_s": seconds[2],
        "peak_rss_kib": int(memory),
    }


def resource_limits() -> None:
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    resource.setrlimit(resource.RLIMIT_FSIZE, (FILE_LIMIT, FILE_LIMIT))


def tool_output(
    argv: Sequence[str], env: Mapping[str, str], scratch: Path, data: bytes | None = None
) -> str:
    result = subprocess.run(
        argv,
        cwd=scratch,
        env=env,
        input=data,
        stderr=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        timeout=10,
        check=False,
    )
    check(result.returncode == 0 and len(result.stdout) < FILE_LIMIT, "profiling-tool")
    return result.stdout.decode("utf-8")


def run(argv: Sequence[str], env: Mapping[str, str], scratch: Path, expected: str) -> int:
    stdout = scratch / "workload.txt"
    with (
        stdout.open("wb") as target,
        subprocess.Popen(
            argv,
            cwd=scratch,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=target,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
            # The collector is a single-threaded command.
            preexec_fn=resource_limits,  # noqa: PLW1509
        ) as child,
    ):
        try:
            check(child.wait(timeout=TIMEOUT) == 0, "workload-execution")
        except subprocess.TimeoutExpired as error:
            with suppress(ProcessLookupError):
                os.killpg(child.pid, signal.SIGKILL)
            raise Rejected("workload-timeout") from error
    check(sha(bounded(stdout, 1024)) == expected, "workload-result")
    return child.pid


def exact_dump(scratch: Path, prefix: str, pid: int) -> bytes:
    matches = tuple(scratch.glob(prefix + ".*"))
    path = scratch / f"{prefix}.{pid}"
    check(matches == (path,) and path.is_file() and not path.is_symlink(), "profile-files")
    return bounded(path)


def executable_hash(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def collect(binary: Path, expected_sha: str, spec: WorkloadSpec) -> dict[str, object]:
    expected = spec.stdout_sha256
    check(executable_hash(binary) == expected_sha, "binary-identity")
    with tempfile.TemporaryDirectory(prefix="evidence-p05-") as directory:
        scratch = Path(directory)
        home = scratch / "home"
        home.mkdir()
        env = {
            "HOME": str(home),
            "PATH": "/usr/bin:/bin",
            "LC_ALL": "C",
            "DEBUGINFOD_URLS": "",
        }
        valgrind = "/usr/bin/valgrind"
        version = tool_output([valgrind, "--version"], env, scratch).strip()
        check(re.fullmatch(r"valgrind-[0-9.]+", version) is not None, "valgrind-version")
        ids = re.findall(
            r"Build ID:\s+([a-f0-9]{8,128})",
            tool_output(["/usr/bin/readelf", "-n", str(binary)], env, scratch),
        )
        check(len(ids) == 1, "elf-build-id")
        samples = []
        for _ in range(3):
            run(
                [
                    "/usr/bin/time",
                    "-f",
                    "%U\t%S\t%e\t%M",
                    "-o",
                    "native.tsv",
                    "--",
                    str(binary),
                ],
                env,
                scratch,
                expected,
            )
            samples.append(time_counts(bounded(scratch / "native.tsv", 256)))
        pid = run([valgrind, *CALLGRIND, str(binary)], env, scratch, expected)
        total, own = profile_counts(exact_dump(scratch, "callgrind", pid), binary, (), pid)
        names = tool_output(
            ["/usr/bin/c++filt", "--format=rust"],
            env,
            scratch,
            ("\n".join(own) + "\n").encode(),
        ).splitlines()
        functions = {}
        for name, instructions in zip(names, own.values(), strict=True):
            label = spec.functions.get(re.sub(r"::h[0-9a-f]{16}$", "", name))
            if label is not None:
                functions[label] = functions.get(label, 0) + instructions
        check(functions.get(spec.required_label, 0) > 0, "workload-symbol")
        pid = run([valgrind, *DHAT, str(binary)], env, scratch, expected)
        heap = heap_counts(exact_dump(scratch, "dhat", pid), binary, pid)
    check(executable_hash(binary) == expected_sha, "binary-identity")
    return {
        "workload": workload(spec),
        "binary": {"sha256": expected_sha, "elf_build_id": ids[0]},
        "native": {"source": "gnu-time", "samples": samples},
        "instructions": {
            "source": version + "-callgrind",
            "event": "Ir",
            "total_self_instructions": total,
            "executable_self_instructions": sum(own.values()),
            "function_self_instructions": functions,
        },
        "heap": {
            "source": version + "-dhat-heap-v2",
            "boundary": "whole-process",
            **heap,
        },
    }


def fields(value: object, names: str) -> TypeGuard[dict[str, Any]]:
    return isinstance(value, dict) and value.keys() == set(names.split())


def verify(
    directory: Path, identity: ReceiptIdentity, binary_sha: str, spec: WorkloadSpec
) -> dict[str, object]:
    files = tuple(directory.iterdir())
    check(
        {path.name for path in files} == {"receipt.json", "SHA256SUMS"}
        and all(path.is_file() and not path.is_symlink() for path in files),
        "receipt-files",
    )
    body = bounded(directory / "receipt.json", 16384)
    check(
        bounded(directory / "SHA256SUMS", 128) == f"{sha(body)}  receipt.json\n".encode(),
        "receipt-checksum",
    )
    value = parse(body)
    if not fields(value, "schema identity build status workload binary native instructions heap"):
        raise Rejected("receipt-identity")
    check(
        value["schema"] == SCHEMA
        and value["status"] == "complete"
        and value["identity"] == identity
        and value["build"]
        == {
            "compiler": "rustc 1.101.0",
            "target": "aarch64-unknown-linux-gnu",
            "profile": "release",
        }
        and value["workload"] == workload(spec),
        "receipt-identity",
    )
    binary = value["binary"]
    check(
        fields(binary, "sha256 elf_build_id")
        and binary["sha256"] == binary_sha
        and isinstance(binary["elf_build_id"], str)
        and re.fullmatch("[0-9a-f]{8,128}", binary["elf_build_id"]),
        "receipt-binary",
    )
    native = value["native"]
    check(
        fields(native, "source samples")
        and native["source"] == "gnu-time"
        and isinstance(native["samples"], list)
        and len(native["samples"]) == 3,
        "receipt-native",
    )
    for sample in native["samples"]:
        check(
            fields(sample, "user_cpu_s system_cpu_s elapsed_s peak_rss_kib")
            and count(sample["peak_rss_kib"])
            and sample["peak_rss_kib"] > 0
            and all(
                type(sample[key]) in (float, int) and 0 <= sample[key] <= TIMEOUT * 4
                for key in ("user_cpu_s", "system_cpu_s", "elapsed_s")
            ),
            "receipt-native",
        )
    cpu = value["instructions"]
    check(
        fields(
            cpu,
            "source event total_self_instructions executable_self_instructions "
            "function_self_instructions",
        )
        and isinstance(cpu["source"], str)
        and re.fullmatch(r"valgrind-[0-9.]+-callgrind", cpu["source"])
        and cpu["event"] == "Ir"
        and all(
            count(cpu[key]) and cpu[key] > 0
            for key in ("total_self_instructions", "executable_self_instructions")
        ),
        "receipt-instructions",
    )
    labels = cpu["function_self_instructions"]
    check(
        isinstance(labels, dict)
        and labels.keys() <= set(spec.functions.values())
        and all(count(item) and item > 0 for item in labels.values())
        and labels.get(spec.required_label, 0) > 0
        and sum(labels.values())
        <= cpu["executable_self_instructions"]
        <= cpu["total_self_instructions"],
        "receipt-instructions",
    )
    heap = value["heap"]
    check(
        fields(heap, "source boundary " + " ".join(METRICS))
        and heap["source"] == cpu["source"].removesuffix("-callgrind") + "-dhat-heap-v2"
        and heap["boundary"] == "whole-process"
        and all(count(heap[key]) and heap[key] > 0 for key in METRICS)
        and heap["peak_live_bytes"] <= heap["allocated_bytes"]
        and heap["live_allocations_at_peak"] <= heap["allocation_count"],
        "receipt-heap",
    )
    return cast("dict[str, object]", value)


def load_spec(profile: str = "rollback") -> WorkloadSpec:
    """Read only the closed configuration under the reviewed workflow tree."""
    check(profile in PROFILE_SPECS, "workload-profile")
    spec = parse(bounded(Path(__file__).with_name(PROFILE_SPECS[profile]), 4096))
    if not fields(
        spec, "binary_name workload_id work_units stdout_sha256 functions required_label"
    ):
        raise Rejected("workload-spec")
    spec["repository_id"] = os.environ.get("WORKBENCH_CI_REPOSITORY_ID", "")
    for field, pattern in (
        ("repository_id", "[1-9][0-9]{0,19}"),
        ("binary_name", "[a-z][a-z0-9_]{1,63}"),
        ("workload_id", "[a-z][a-z0-9-]{1,63}"),
        ("stdout_sha256", "[0-9a-f]{64}"),
        ("required_label", "[a-z][a-z0-9-]{1,63}"),
    ):
        check(
            isinstance(spec[field], str) and re.fullmatch(pattern, spec[field]),
            "workload-spec",
        )
    labels = spec["functions"]
    check(
        count(spec["work_units"])
        and spec["work_units"] > 0
        and isinstance(labels, dict)
        and 0 < len(labels) <= 10
        and all(
            re.fullmatch(r"[a-zA-Z0-9_:]{1,160}", symbol)
            and isinstance(label, str)
            and re.fullmatch("[a-z][a-z0-9-]{1,63}", label)
            for symbol, label in labels.items()
        )
        and spec["required_label"] in labels.values(),
        "workload-spec",
    )
    return WorkloadSpec(
        repository_id=spec["repository_id"],
        binary_name=spec["binary_name"],
        workload_id=spec["workload_id"],
        work_units=spec["work_units"],
        stdout_sha256=spec["stdout_sha256"],
        functions=labels,
        required_label=spec["required_label"],
    )


def workload(spec: WorkloadSpec) -> dict[str, str | int]:
    return {
        "id": spec.workload_id,
        "work_units": spec.work_units,
        "stdout_sha256": spec.stdout_sha256,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", choices=PROFILE_SPECS, default="rollback")
    for key in ("repo-id", "source", "workflow", "run", "attempt"):
        parser.add_argument("--" + key, required=True)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--binary-sha")
    parser.add_argument("--failure", choices=("profile-preparation",))
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    spec = load_spec(args.profile)
    identity: ReceiptIdentity = {
        "repository_id": args.repo_id,
        "source_sha": args.source,
        "workflow_sha": args.workflow,
        "run_id": args.run,
        "attempt": args.attempt,
    }
    check(
        all(
            re.fullmatch(r"[1-9][0-9]{0,19}", value)
            for value in (args.repo_id, args.run, args.attempt)
        )
        and all(re.fullmatch("[0-9a-f]{40}", value) for value in (args.source, args.workflow)),
        "receipt-identity",
    )
    check(args.repo_id == spec.repository_id, "workload-identity")
    args.out.mkdir(mode=0o700)
    receipt: dict[str, object] = {
        "schema": SCHEMA,
        "identity": identity,
        "build": {
            "compiler": "rustc 1.101.0",
            "target": "aarch64-unknown-linux-gnu",
            "profile": "release",
        },
    }
    if args.failure:
        check(args.binary is None and args.binary_sha is None, "failure-identity")
        receipt.update(status="failed", failure=args.failure)
    else:
        try:
            check(
                args.binary is not None
                and args.binary_sha is not None
                and re.fullmatch("[0-9a-f]{64}", args.binary_sha)
                and args.binary.resolve().name == spec.binary_name,
                "binary-identity",
            )
            receipt.update(
                status="complete",
                **collect(args.binary.resolve(), args.binary_sha, spec),
            )
        except Rejected as error:
            receipt.update(status="failed", failure=str(error))
        # Failure receipts can run on the runner Python before Mise is available.
        except (OSError, ValueError, subprocess.SubprocessError):  # fmt: skip
            receipt.update(status="failed", failure="profiling-io")
    body = (
        json.dumps(receipt, sort_keys=True, separators=(",", ":"), allow_nan=False) + "\n"
    ).encode()
    (args.out / "receipt.json").write_bytes(body)
    (args.out / "SHA256SUMS").write_text(f"{sha(body)}  receipt.json\n", encoding="ascii")
    if receipt["status"] != "complete":
        return 1
    verify(args.out, identity, args.binary_sha, spec)
    return 0


if __name__ == "__main__":
    sys.exit(main())

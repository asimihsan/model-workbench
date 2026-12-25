"""Profile labeled and shadow Two-Phase Commit oracles in fresh processes."""

import gzip
import hashlib
import json
import os
import signal
import subprocess
import sys
from contextlib import suppress
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "profile-ci"))
from collect_profile import bounded, heap_counts, profile_counts, time_counts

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


def sample(binary, command, mode, output):
    env = {"HOME": str(output), "PATH": "/usr/bin:/bin", "LC_ALL": "C", "DEBUGINFOD_URLS": ""}
    env["WORKBENCH_W18_MODE"] = mode
    with subprocess.Popen(
        [*command, str(binary), *ARGS],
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
    prefixes = [
        line.split("W18_SHADOW ", 1)[1]
        for line in stdout.decode().splitlines()
        if "W18_SHADOW " in line
    ]
    if len(prefixes) != 1:
        raise ValueError(f"missing or ambiguous profile record in {mode}")
    record = json.loads(prefixes[0])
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
    return record, pid


def measure(binary, mode, output):
    samples = []
    expected = None
    time_file = output / "time.tsv"
    for _ in range(3):
        record, _ = sample(
            binary,
            ["/usr/bin/time", "-f", "%U\t%S\t%e\t%M", "-o", str(time_file)],
            mode,
            output,
        )
        if expected is not None and expected != record:
            raise ValueError("native comparison output changed between samples")
        expected = record
        samples.append(time_counts(bounded(time_file, 256)))
        time_file.unlink()

    pids = {}
    profiles = {}
    for tool, opts in (
        ("callgrind", CALLGRIND_OPTIONS),
        ("dhat", ("--mode=heap",)),
    ):
        path = output / f"{mode}.{tool}"
        command = [
            "/usr/bin/valgrind",
            f"--tool={tool}",
            "--vgdb=no",
            "--trace-children=no",
            "--error-exitcode=77",
            f"--{tool}-out-file={path}",
            *opts,
        ]
        record, pids[tool] = sample(binary, command, mode, output)
        if record != expected:
            raise ValueError("profile comparison output differs from native")
        raw = bounded(path, 16 * 1024 * 1024)
        if tool == "callgrind":
            total, own = profile_counts(raw, binary, ARGS, pids[tool])
            profiles.update(instructions=total, binary_instructions=sum(own.values()))
        else:
            profiles["heap"] = heap_counts(raw, " ".join((str(binary), *ARGS)), pids[tool])
        path.with_suffix(path.suffix + ".gz").write_bytes(gzip.compress(raw, mtime=0))
        path.unlink()
    return {"workload": expected, "native": samples, "pids": pids, **profiles}


def main(binary, output):
    with binary.open("rb") as source:
        binary_sha = hashlib.file_digest(source, "sha256").hexdigest()
    receipt = {
        "revision": os.environ["GITHUB_SHA"],
        "source": os.environ["GITHUB_SHA"],
        "run": os.environ["GITHUB_RUN_ID"],
        "attempt": os.environ["GITHUB_RUN_ATTEMPT"],
        "binary": str(binary),
        "binary_sha256": binary_sha,
        "models": {},
    }
    for mode in MODES:
        receipt["models"][mode] = measure(binary, mode, output)
    labeled = receipt["models"]["oracle"]["workload"]
    for mode in ("engine", "shadow"):
        actual = receipt["models"][mode]["workload"]
        if actual["outcome"] == "holds" and any(
            actual[k] != labeled[k] for k in ("states", "named_edges")
        ):
            raise ValueError(f"{mode} changed the labeled counts")
    payload = (json.dumps(receipt, indent=2, sort_keys=True) + "\n").encode()
    (output / "comparison.json").write_bytes(payload)
    print(f"WORKBENCH_W18_SHADOW_PROFILE {hashlib.sha256(payload).hexdigest()}")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())

# SPDX-License-Identifier: MPL-2.0
"""Compare bounded authorization searches across scopes with pinned Apalache."""

import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
from dataclasses import asdict, dataclass
from pathlib import Path

from check_tlc import MODEL, Query, configuration
from generate import LEVELS, Scope, near_small
from measure_process import Measurement, run_process
from verify_apalache_trace import verify_witness

JAR_SHA256 = "f2d43f2e279a657be50b2ecec3a013ba2915266008a2562b38412c3269347dc9"
VERSION = "0.63.0"
CROSS = Query("CrossWorkspace", "AccessIsLocal")
JOINT = Query("JointPromotion", "NoUnexpectedAdmin", 5)


@dataclass(frozen=True)
class Case:
    query: Query
    length: int
    violation: bool = False


CASES = (
    *(Case(Query("Repaired", "AuthorizationSafe"), depth) for depth in range(2, 6)),
    Case(CROSS, 2),
    Case(CROSS, 3, True),
    Case(JOINT, 4),
    Case(JOINT, 5, True),
)


@dataclass(frozen=True)
class CaseReceipt:
    scope: Scope
    query: Query
    maximum_actions: int
    outcome: str
    config_sha256: str
    expected_counterexample: bool
    measurement: Measurement
    witness_actions: tuple[str, ...] | None = None
    witness_sha256: str | None = None

    def record(self, scope_name: str) -> dict[str, object]:
        record: dict[str, object] = {
            "scope": self.scope.record(),
            "scope_name": scope_name,
            "policy": self.query.policy,
            "invariant": self.query.invariant,
            "maximum_actions": self.maximum_actions,
            "outcome": self.outcome,
            "config_sha256": self.config_sha256,
            "expected_counterexample": self.expected_counterexample,
            **asdict(self.measurement),
        }
        if self.witness_actions is not None:
            record["witness_actions"] = self.witness_actions
            record["witness_sha256"] = self.witness_sha256
        return record


def is_complete(outcome: str) -> bool:
    return outcome in {"violation", "no_counterexample_within_bound"}


def sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def checkout_sources(root: Path, revision: str, *, exact: bool) -> dict[str, str]:
    directory = MODEL.parent.parent
    paths = [
        MODEL,
        *(
            directory / name
            for name in (
                "check_apalache.py",
                "check_tlc.py",
                "generate.py",
                "measure_process.py",
                "verify_apalache_trace.py",
            )
        ),
    ]
    sources = {str(path.resolve().relative_to(root)): sha256(path) for path in paths}
    if exact:
        for name, digest in sources.items():
            blob = subprocess.check_output(
                ["git", "show", f"{revision}:{name}"], cwd=root, timeout=10
            )
            if hashlib.sha256(blob).hexdigest() != digest:
                raise ValueError(f"Checkout source differs from the expected revision: {name}")
    return sources


def bounded_result(stdout: str, code: int, case: Case) -> str:
    for kind, property_name in (("init", "Init"), ("next", "Next"), ("inv", case.query.invariant)):
        if re.findall(
            rf"(?m)^ +> Using {kind} predicate\(s\) (.+?) from the TLC config +I@", stdout
        ) != [property_name]:
            raise ValueError("Apalache log does not match the configured query")
    if (
        len(re.findall(r"(?m)^Using CHECK_DEADLOCK=false from the TLC configuration\. +W@", stdout))
        != 1
    ):
        raise ValueError("Apalache log does not match the configured deadlock convention")
    outcomes = re.findall(r"(?m)^The outcome is: (\S+) +I@", stdout)
    exits = re.findall(r"(?m)^EXITCODE: (.+)$", stdout)
    depths = re.findall(r"(?m)^Checker reports no error up to computation length (\d+) +I@", stdout)
    if code == 0 and outcomes == ["NoError"] and exits == ["OK"] and depths == [str(case.length)]:
        return "no_counterexample_within_bound"
    if code == 12 and outcomes == ["Error"] and exits == ["ERROR (12)"] and not depths:
        return "violation"
    raise ValueError("Apalache did not report a matching bounded terminal result")


def run(
    args: argparse.Namespace,
    scope: Scope,
    case: Case,
    directory: Path,
    model_sha: str,
) -> CaseReceipt:
    directory.mkdir()
    model = directory / MODEL.name
    config = model.with_suffix(".cfg")
    shutil.copyfile(MODEL, model)
    if sha256(model) != model_sha:
        raise ValueError("TLA+ source changed during the comparison")
    config.write_text(configuration(scope, case.query), encoding="utf-8")
    config_sha = sha256(config)
    stdout, stderr = directory / "stdout", directory / "stderr"
    measured = run_process(
        [
            args.java,
            "--sun-misc-unsafe-memory-access=allow",
            f"-Xmx{args.heap_mib}m",
            "-XX:ActiveProcessorCount=1",
            f"-Djava.io.tmpdir={directory}",
            "-jar",
            args.jar,
            "--out-dir=./checker",
            "check",
            f"--config={config.name}",
            f"--length={case.length}",
            model.name,
        ],
        directory,
        stdout,
        stderr,
        args.seconds,
        args.rss_mib * 1024,
    )
    content = stdout.read_text(encoding="utf-8")
    if sha256(model) != model_sha or sha256(config) != config_sha:
        raise ValueError("Apalache inputs changed during a case")
    if measured.limit is not None:
        outcome = measured.limit
    elif measured.exit_code and "java.lang.OutOfMemoryError" in content + stderr.read_text(
        encoding="utf-8"
    ):
        outcome = "memory_cutoff"
    else:
        outcome = bounded_result(content, measured.exit_code, case)
        if f"APALACHE version: {VERSION} " not in content:
            raise ValueError("Unexpected Apalache tool version")
    witness_actions = None
    witness_sha256 = None
    if outcome == "violation" and case.violation:
        (trace,) = (directory / "checker").rglob("violation1.itf.json")
        witness_actions = verify_witness(json.loads(trace.read_bytes()), scope, case.query)
        witness_sha256 = sha256(trace)
    return CaseReceipt(
        scope,
        case.query,
        case.length,
        outcome,
        config_sha,
        case.violation,
        measured,
        witness_actions,
        witness_sha256,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    supported_scopes = LEVELS | near_small()
    parser.add_argument("--scope", choices=supported_scopes, action="append")
    parser.add_argument("--seconds", type=int, default=10)
    parser.add_argument("--heap-mib", type=int, default=512)
    parser.add_argument("--rss-mib", type=int, default=768)
    parser.add_argument("--require-complete", action="store_true")
    parser.add_argument("--expected-revision")
    args = parser.parse_args()
    scopes = args.scope or ["small", "medium", "large"]
    if sys.platform != "linux" or not 0 < args.heap_mib < args.rss_mib or args.seconds <= 0:
        parser.error("requires Linux with positive budgets and heap below the RSS ceiling")
    if len(set(scopes)) != len(scopes):
        parser.error("each scope may appear only once")
    args.java = args.java.resolve(strict=True)
    args.jar = args.jar.resolve(strict=True)
    if sha256(args.jar) != JAR_SHA256:
        parser.error("Apalache jar checksum does not match")
    cpu = min(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {cpu})
    root = Path(
        subprocess.check_output(
            ["git", "rev-parse", "--show-toplevel"], text=True, timeout=10
        ).strip()
    )
    revision = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=root, text=True, timeout=10
    ).strip()
    if args.expected_revision is not None and args.expected_revision != revision:
        parser.error("checkout revision differs from the expected revision")
    dirty = bool(
        subprocess.check_output(
            ["git", "status", "--porcelain", "--untracked-files=no"], cwd=root, timeout=10
        )
    )
    source_hashes = checkout_sources(root, revision, exact=args.expected_revision is not None)
    output = args.output.resolve()
    output.mkdir()
    manifest = {
        "schema": "model-workbench/authorization-apalache/v1",
        "tool_version": VERSION,
        "jar_sha256": JAR_SHA256,
        "java_sha256": sha256(args.java),
        "source_sha256": sha256(MODEL),
        "workbench_revision": revision,
        "dirty_checkout": dirty,
        "source_files": source_hashes,
        "scopes": scopes,
        "platform": platform.platform(),
        "cpu": cpu,
        "wall_limit_seconds": args.seconds,
        "rss_limit_mib": args.rss_mib,
        "heap_limit_mib": args.heap_mib,
        "all_requested_cases_recorded": False,
        "completed_cases": None,
        "cutoff_cases": None,
    }
    (output / "benchmark.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    completed_count = 0
    cutoff_count = 0
    with (output / "results.jsonl").open("x", encoding="utf-8") as results:
        for name in scopes:
            for case in CASES:
                if name == "tiny" and case.query == CROSS:
                    continue
                directory = output / f"{name}-{case.query.policy}-{case.length}"
                receipt = run(
                    args, supported_scopes[name], case, directory, manifest["source_sha256"]
                )
                print(json.dumps(receipt.record(name)), file=results, flush=True)
                if is_complete(receipt.outcome):
                    completed_count += 1
                    if (receipt.outcome == "violation") != case.violation:
                        raise ValueError(f"Unexpected symbolic verdict for {directory.name}")
                else:
                    cutoff_count += 1
    if (
        checkout_sources(root, revision, exact=False) != source_hashes
        or subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=root, text=True, timeout=10
        ).strip()
        != revision
        or sha256(args.java) != manifest["java_sha256"]
        or sha256(args.jar) != JAR_SHA256
    ):
        raise ValueError("Apalache input or executable changed during the comparison")
    manifest.update(
        all_requested_cases_recorded=True,
        completed_cases=completed_count,
        cutoff_cases=cutoff_count,
    )
    (output / "benchmark.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    if args.require_complete and cutoff_count:
        raise SystemExit(f"{cutoff_count} bounded authorization checks did not complete")


if __name__ == "__main__":
    main()

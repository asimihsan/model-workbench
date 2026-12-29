"""Check the first generalized Ben-Or disagreement with pinned Apalache."""

import argparse
import hashlib
import json
import re
import subprocess
from dataclasses import asdict
from pathlib import Path
from tempfile import TemporaryDirectory
from time import monotonic
from typing import Any

from apalache_schedule import read_trace
from check_apalache import JAR_SHA256, VERSION, Case, bounded_result, sha256
from check_one_round import require
from check_rounds import MODEL, SCOPES, reference
from check_tlc import Query
from measure_process import run_process
from round_apalache_witness import verify_trace
from round_external_graph import MODULE
from round_workbench_replay import encode, envelope, replay_pair, swap_last_receiver

CASES = tuple(
    Case(Query(name, "Agreement"), depth, depth == 11)
    for name in ("WeakTwo", "WeakThree")
    for depth in (10, 11)
)


def check_case(
    java: Path,
    jar: Path,
    cli: Path | None,
    root: Path,
    case: Case,
    source: str,
    *,
    retain_cutoff: bool = False,
) -> dict[str, Any]:
    name = case.query.policy
    scope = SCOPES[name]
    earliest = reference(scope)[2].get(case.query.invariant)
    require(
        (earliest is not None and earliest <= case.length) == case.violation,
        "The independent oracle disagrees with the selected depth",
    )
    folder = root / f"{name}-{case.length}"
    folder.mkdir()
    module = folder / MODULE.name
    module.write_text(source, encoding="utf-8")
    config = folder / "case.cfg"
    config.write_text(
        f"CONSTANTS Rounds = {scope.rounds}\n"
        f"          FreeCount = {scope.free}\n"
        f"          DecisionVotes = {scope.threshold}\n"
        "INIT Init\nNEXT Next\nCHECK_DEADLOCK FALSE\nINVARIANT Agreement\n",
        encoding="utf-8",
    )
    source_digest, config_digest = sha256(module), sha256(config)
    stdout = folder / "check.stdout"
    with TemporaryDirectory(prefix="ben-or-java-") as java_tmp:
        sample = run_process(
            [
                java,
                "--sun-misc-unsafe-memory-access=allow",
                "-XX:ActiveProcessorCount=1",
                "-Xmx512m",
                f"-Djava.io.tmpdir={java_tmp}",
                "-jar",
                jar,
                "--out-dir=./checker",
                "check",
                "--config=case.cfg",
                f"--length={case.length}",
                module.name,
            ],
            folder,
            stdout,
            folder / "check.stderr",
            60,
            768 * 1024,
        )
    require(
        sha256(module) == source_digest and sha256(config) == config_digest,
        "Changed Apalache source or configuration",
    )
    log = stdout.read_text(encoding="utf-8")
    cutoff = sample.limit
    if (
        cutoff is None
        and sample.exit_code
        and "java.lang.OutOfMemoryError"
        in (log + (folder / "check.stderr").read_text(encoding="utf-8"))
    ):
        cutoff = "java_heap_cutoff"
    if cutoff is not None:
        require(retain_cutoff, f"{folder.name} incomplete")
        return {
            "scenario": name,
            "bound": case.length,
            "outcome": cutoff,
            "scope": asdict(scope),
            "module_sha256": source_digest,
            "config_sha256": config_digest,
            "measurement": asdict(sample),
        }
    require(f"APALACHE version: {VERSION} " in log, "Unexpected Apalache version")
    outcome = bounded_result(log, sample.exit_code, case)
    require((outcome == "violation") == case.violation, "Unexpected bounded result")
    traces = list((folder / "checker").rglob("violation1.itf.json"))
    require(len(traces) == int(case.violation), "Unexpected Apalache trace count")
    actions = None
    trace_digest = None
    replay = None
    rejected = []
    if traces:
        start = monotonic()
        raw = traces[0].read_bytes()
        trace_digest = hashlib.sha256(raw).hexdigest()
        trace = read_trace(raw)
        payload, actions = encode(trace, name, case.length, MODEL)
        require(len(actions) == earliest, "The witness does not match the first failing depth")
        accepted = folder / "workbench-trace.json"
        changed = folder / "wrong-recipient-trace.json"
        accepted_bytes = envelope(payload)
        accepted.write_bytes(accepted_bytes)
        translation_seconds = monotonic() - start
        changed_bytes = envelope(swap_last_receiver(payload))
        changed.write_bytes(changed_bytes)
        replay = {
            "trace_sha256": hashlib.sha256(accepted_bytes).hexdigest(),
            "negative_trace_sha256": hashlib.sha256(changed_bytes).hexdigest(),
            "translation_seconds": translation_seconds,
            "native": replay_pair(cli, MODEL, accepted, changed, name) if cli is not None else None,
        }
        require(
            sha256(traces[0]) == trace_digest
            and sha256(accepted) == replay["trace_sha256"]
            and sha256(changed) == replay["negative_trace_sha256"],
            "Trace changed during verification",
        )
        for key in ("params", "vars"):
            invalid = dict(trace)
            invalid[key] = dict.fromkeys(trace[key])
            try:
                verify_trace(invalid, scope, case.length)
            except ValueError:
                rejected.append(key)
            else:
                raise ValueError(f"Object-valued {key} was accepted as an ITF array")
    return {
        "scenario": name,
        "bound": case.length,
        "outcome": outcome,
        "first_failure_in_reference": earliest,
        "scope": asdict(scope),
        "module_sha256": source_digest,
        "config_sha256": config_digest,
        "measurement": asdict(sample),
        "actions": actions,
        "rejected_non_array_inventories": rejected,
        "trace_sha256": trace_digest,
        "workbench_trace": replay,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument(
        "--cli", type=Path, help="strictly replay the converted traces with this CLI"
    )
    parser.add_argument("--revision", help="exact engine revision stamped into --cli")
    args = parser.parse_args()
    if (args.cli is None) != (args.revision is None):
        parser.error("--cli and --revision must be supplied together")
    java = args.java.resolve(strict=True)
    jar = args.jar.resolve(strict=True)
    require(sha256(jar) == JAR_SHA256, "Unexpected Apalache binary")
    cli = args.cli.resolve(strict=True) if args.cli is not None else None
    native = None
    if cli is not None:
        version = subprocess.check_output([cli, "--version"], text=True, timeout=10).strip()
        require(
            re.fullmatch(r"[0-9a-f]{40}", args.revision) is not None
            and version.endswith(f"(revision {args.revision})"),
            "The Workbench executable must carry the expected exact revision",
        )
        native = {"revision": args.revision, "version": version, "binary_sha256": sha256(cli)}
    output = args.output.resolve()
    output.mkdir()
    source = MODULE.read_text(encoding="utf-8")
    model_digest = sha256(MODULE.with_name("replica_rounds.model"))
    source_digest = sha256(MODULE)
    rows = [check_case(java, jar, cli, output, case, source) for case in CASES]
    if cli is not None and native is not None:
        require(sha256(cli) == native["binary_sha256"], "Workbench executable changed")
    require(
        sha256(MODULE) == source_digest
        and sha256(MODULE.with_name("replica_rounds.model")) == model_digest,
        "The round models changed during the Apalache controls",
    )
    report = {
        "apalache_version": VERSION,
        "apalache_sha256": JAR_SHA256,
        "module_sha256": source_digest,
        "workbench_source_sha256": model_digest,
        "native_replay_engine": native,
        "rows": rows,
    }
    (output / "round-apalache-audit.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    for row in rows:
        print(f"{row['scenario']} through {row['bound']} actions: {row['outcome']}")


if __name__ == "__main__":
    main()

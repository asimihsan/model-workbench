"""Check the first generalized Ben-Or disagreement with pinned Apalache."""

import argparse
import json
from dataclasses import asdict
from pathlib import Path
from typing import Any

from apalache_schedule import read_trace
from check_apalache import JAR_SHA256, VERSION, Case, bounded_result, sha256
from check_one_round import require
from check_rounds import SCOPES, reference
from check_tlc import Query
from measure_process import run_process
from round_apalache_witness import verify_trace
from round_external_graph import MODULE

CASES = tuple(
    Case(Query(name, "Agreement"), depth, depth == 11)
    for name in ("WeakTwo", "WeakThree")
    for depth in (10, 11)
)


def check_case(java: Path, jar: Path, root: Path, case: Case, source: str) -> dict[str, Any]:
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
    sample = run_process(
        [
            java,
            "--sun-misc-unsafe-memory-access=allow",
            "-XX:ActiveProcessorCount=1",
            "-Xmx512m",
            f"-Djava.io.tmpdir={folder}",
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
    require(sample.limit is None, f"{folder.name} incomplete")
    require(
        sha256(module) == source_digest and sha256(config) == config_digest,
        "Changed Apalache source or configuration",
    )
    log = stdout.read_text(encoding="utf-8")
    require(f"APALACHE version: {VERSION} " in log, "Unexpected Apalache version")
    outcome = bounded_result(log, sample.exit_code, case)
    require((outcome == "violation") == case.violation, "Unexpected bounded result")
    traces = list((folder / "checker").rglob("violation1.itf.json"))
    require(len(traces) == int(case.violation), "Unexpected Apalache trace count")
    actions = None
    rejected = []
    if traces:
        trace = read_trace(traces[0].read_bytes())
        actions = verify_trace(trace, scope, case.length)
        require(len(actions) == earliest, "The witness does not match the first failing depth")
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
        "trace_sha256": sha256(traces[0]) if traces else None,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    args = parser.parse_args()
    java = args.java.resolve(strict=True)
    jar = args.jar.resolve(strict=True)
    require(sha256(jar) == JAR_SHA256, "Unexpected Apalache binary")
    output = args.output.resolve()
    output.mkdir()
    source = MODULE.read_text(encoding="utf-8")
    model_digest = sha256(MODULE.with_name("replica_rounds.model"))
    source_digest = sha256(MODULE)
    rows = [check_case(java, jar, output, case, source) for case in CASES]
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
        "rows": rows,
    }
    (output / "round-apalache-audit.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    for row in rows:
        print(f"{row['scenario']} through {row['bound']} actions: {row['outcome']}")


if __name__ == "__main__":
    main()

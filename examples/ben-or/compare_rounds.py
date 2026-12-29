"""Interleave native and bounded Apalache checks on matched Ben-Or scopes."""

import argparse
import json
import os
import shutil
import subprocess
from pathlib import Path

from benchmark import sha
from benchmark_rounds import EXTENDED, sample
from check_apalache import JAR_SHA256, VERSION, Case
from check_one_round import require
from check_rounds import MODEL, SCOPES, reference
from check_tlc import Query
from delayed_oracle import NODES
from round_apalache_controls import check_case
from round_external_graph import MODULE

SCENARIOS = ("WeakTwo", "WeakThree", "TwoFree", "ThreeFree")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("revision")
    parser.add_argument("output", type=Path)
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--trials", type=int, default=6, choices=range(2, 31), metavar="2..30")
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    java = args.java.resolve(strict=True)
    jar = args.jar.resolve(strict=True)
    version = subprocess.check_output([cli, "--version"], text=True, timeout=10).strip()
    require(
        len(args.revision) == 40
        and all(c in "0123456789abcdef" for c in args.revision)
        and version.endswith(f"(revision {args.revision})"),
        "Expected a revision-stamped native binary",
    )
    require(sha(jar) == JAR_SHA256, "Unexpected Apalache binary")
    java_version = subprocess.check_output([java, "--version"], text=True, timeout=10).strip()
    for name in SCENARIOS:
        reference(SCOPES[name])
    binary, model, module, java_digest = map(sha, (cli, MODEL, MODULE, java))
    source = MODULE.read_text(encoding="utf-8")
    cpu = min(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {cpu})
    root = args.output.resolve()
    root.mkdir()
    rows = []
    for trial in range(args.trials):
        for index, name in enumerate(SCENARIOS):
            weak = name.startswith("Weak")
            # Independent receive histories put an upper bound on all strict
            # paths. For weak thresholds both oracles establish the first
            # failure at depth 11.
            depth = 11 if weak else (2 * SCOPES[name].rounds - 1) * len(NODES)
            case = Case(Query(name, "Agreement"), depth, weak)
            directory = root / f"{trial + 1:02}-{name}"
            native = directory / "native"
            external = directory / "apalache"
            native.mkdir(parents=True)
            external.mkdir()
            shutil.copyfile(MODEL, native / MODEL.name)
            order = ("native", "apalache") if (trial + index) % 2 == 0 else ("apalache", "native")
            row = {"trial": trial + 1, "scenario": name, "order": order}
            for engine in order:
                if engine == "native":
                    measurement = sample(
                        cli, native, args.revision, name, "Agreement", EXTENDED, retain_cutoff=True
                    )
                else:
                    measurement = check_case(
                        java, jar, cli, external, case, source, retain_cutoff=True
                    )
                    case_dir = external / f"{name}-{depth}"
                    (case_dir / "check.measurement.json").write_text(
                        json.dumps(measurement["measurement"]) + "\n"
                    )
                    diagnostics = case_dir / "checker"
                    if measurement["outcome"] == "violation":
                        (trace,) = diagnostics.rglob("violation1.itf.json")
                        shutil.copyfile(trace, case_dir / "violation.itf.json")
                        require(
                            sha(case_dir / "violation.itf.json") == measurement["trace_sha256"],
                            "The retained external trace changed",
                        )
                    if diagnostics.is_dir():
                        shutil.rmtree(diagnostics)
                row[engine] = measurement
            require(
                tuple(map(sha, (cli, native / MODEL.name, MODEL, MODULE, java, jar)))
                == (binary, model, model, module, java_digest, JAR_SHA256),
                "Benchmark inputs changed",
            )
            rows.append(row)
            print(f"Finished trial {trial + 1} {name}", flush=True)
    report = {
        "workbench_revision": args.revision,
        "workbench_version": version,
        "workbench_sha256": binary,
        "workbench_model_sha256": model,
        "apalache_version": VERSION,
        "apalache_sha256": JAR_SHA256,
        "java_version": java_version,
        "java_heap_mib": 512,
        "java_sha256": java_digest,
        "apalache_model_sha256": module,
        "cpu": cpu,
        "check_wall_limit_seconds": 60,
        "sampled_memory_limit_kib": 768 * 1024,
        "rows": rows,
    }
    (root / "comparison.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()

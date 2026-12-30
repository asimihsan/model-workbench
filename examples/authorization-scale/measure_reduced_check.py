# SPDX-License-Identifier: MPL-2.0
"""Execute a reduced native check and verify its authorization evidence."""

from dataclasses import asdict
from pathlib import Path
from typing import Any

from compare_projection import AUTHORIZATION_SCOPES, SYMMETRY_CLASSES, Request, decimal, json_object
from measure_process import run_process
from repaired_counts import repaired_class_counts


def run_reduced_check(
    cli: Path,
    request: Request,
    source: Path,
    directory: Path,
    seconds: int,
    rss_kib: int,
) -> dict[str, object]:
    directory.mkdir()
    stdout = directory / "reduced-check.json"
    command: list[str | Path] = [
        cli,
        "check",
        source,
        "--scenario",
        request.scenario,
        "--property",
        request.property,
        "--work-limit",
        str(request.limit),
        "--reduce-safety",
        "--binding-strategy",
        "enumerate",
        "--json",
    ]
    classes = SYMMETRY_CLASSES[request.scope]
    for sort, members in classes:
        command.extend(("--symmetry-class", f"{sort}={','.join(members)}"))
    process = run_process(command, directory, stdout, directory / "stderr", seconds, rss_kib)
    if process.limit is not None:
        return asdict(process) | {
            "outcome": process.limit,
            "count_basis": "representative",
            "states": None,
            "transitions": None,
        }
    row: dict[str, Any] = json_object(stdout.read_bytes())
    expected_request = {
        "scenario": request.scenario,
        "property": request.property,
        "work_limit": str(request.limit),
        "classes": [{"sort": sort, "members": list(members)} for sort, members in classes],
        "trace_requested": False,
    }
    if (
        row["schema"] != "model-workbench/reduced-safety-check/v1"
        or row["engine"]["revision"] != request.revision
        or row["source_sha256"] != request.source_sha256
        or row["request"] != expected_request
        or row["check"]["status"] != "checked"
        or row["trace"] is not None
    ):
        raise ValueError("Reduced check identity does not match the campaign")
    evidence = row["check"]["result"]
    used = decimal(evidence["work"]["used"])
    analysis = decimal(evidence["work"]["analysis"])
    replay = decimal(evidence["work"]["replay"])
    states = decimal(evidence["representatives"])
    edges = decimal(evidence["generated_named_edges"])
    verdict = evidence["verdict"]
    outcome = verdict["kind"]
    if not (0 <= analysis <= used <= request.limit) or replay != 0:
        raise ValueError("Reduced check work exceeds the campaign allowance")
    scope = AUTHORIZATION_SCOPES[request.scope]
    cutoff = None
    if process.exit_code == 0 and verdict == {"kind": "holds"}:
        if (
            evidence["expectation"] != "holds"
            or evidence["judgement"] != "met"
            or (states, edges) != repaired_class_counts(scope)
        ):
            raise ValueError("Reduced check exhaustion differs from the independent graph")
        per_state = scope.users * (5 * scope.workspaces + scope.channels * (scope.roles + 4))
        if used - analysis < states * per_state:
            raise ValueError("Reduced check work falls below the grounded binding count")
    elif process.exit_code == 3 and outcome == "cutoff":
        cutoff = verdict["reason"]
        if (
            set(verdict) != {"kind", "reason"}
            or cutoff not in {"planning", "dependency_analysis", "traversal", "retention"}
            or evidence["expectation"] != "holds"
            or evidence["judgement"] != "unresolved"
            or (
                cutoff in {"planning", "dependency_analysis"}
                and (states or edges or analysis != used)
            )
        ):
            raise ValueError("Reduced check cutoff claims inconsistent evidence")
    else:
        raise ValueError(f"Unexpected reduced check status {process.exit_code}, {outcome!r}")
    return asdict(process) | {
        "outcome": outcome,
        "cutoff": cutoff,
        "count_basis": "representative",
        "states": states,
        "transitions": edges,
        "work": used,
        "analysis_work": analysis,
    }

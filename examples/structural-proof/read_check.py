"""Read the declared single-check report formats used in the migration guide."""

import argparse
import json
import sys
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import cast

VERDICTS = {
    "holds",
    "found",
    "violation",
    "unreachable",
    "instance_found",
    "instance_not_found",
    "no_admissible_configuration",
    "cutoff",
    "unsupported",
}
LEGACY_VERDICTS = {
    verdict.replace("_", "-")
    for verdict in VERDICTS - {"no_admissible_configuration", "unsupported"}
}
ENGINES = {"exhaustive", "owned"}
GENERATORS = {"generic", "structured", "pinned"}
SAT_BASES = {
    "typed_target_witness",
    "reported_contradiction",
    "checked_contradiction",
    "incomplete",
    "unsupported",
}


@dataclass(frozen=True)
class Summary:
    verdict: str
    solver: str
    evidence: str
    work: str | None
    coverage_scope: str


def field(obj: object, key: str) -> object:
    if isinstance(obj, dict) and key in obj:
        return obj[key]
    raise ValueError(f"missing check report field {key}")


def token(value: object, allowed: set[str], name: str) -> str:
    if isinstance(value, str) and value in allowed:
        return value
    raise ValueError(f"unsupported check report {name}")


def work_units(value: object) -> str:
    if (
        not isinstance(value, str)
        or not value.isascii()
        or not value.isdecimal()
        or len(value) > 20
    ):
        raise ValueError("expected a decimal work string")
    units = int(value)
    if units >= 2**64 or str(units) != value:
        raise ValueError("work string is outside the canonical u64 format")
    return value


def record(value: object, name: str) -> dict[str, object]:
    if not isinstance(value, dict) or any(not isinstance(key, str) for key in value):
        raise ValueError(f"expected {name} to be a JSON object")
    return cast("dict[str, object]", value)


def require_pinned_result(result: object, instance: object) -> None:
    if (
        not isinstance(instance, dict)
        or not isinstance(instance.get("scope"), dict)
        or not isinstance(instance.get("bindings"), list)
        or field(result, "expectation") is not None
        or field(result, "judgement") is not None
    ):
        raise ValueError(
            "pinned check lacks its input configuration or claims a scenario judgement"
        )
    result_instance = field(result, "instance")
    if field(field(result, "selection"), "scope") != instance["scope"] or (
        result_instance is not None and result_instance != instance
    ):
        raise ValueError("pinned result disagrees with the input scope or ordered bindings")


def legacy_scope(report: object, result: object) -> str:
    request = record(field(report, "request"), "check request")
    instance = request.get("instance")
    requested = request.get("instance_requested", instance is not None)
    if type(requested) is not bool or (requested != (instance is not None)):
        raise ValueError("legacy instance request disagrees with its input configuration")
    generation = token(field(result, "generation"), GENERATORS, "generator")
    if requested != (generation == "pinned"):
        raise ValueError("legacy pinned generation disagrees with the request")
    if requested:
        require_pinned_result(result, instance)
        return "pinned_configuration"
    return "scenario"


def v2_scope(report: object, result: object, solver: str, evidence: object) -> str:
    request = record(field(report, "request"), "check request")
    solver_details = record(field(result, "solver"), "solver")
    evidence = record(evidence, "evidence")
    requested = "pinned" in request
    reason = field(solver_details, "reason")
    if not isinstance(reason, str) or not reason:
        raise ValueError("invalid v2 solver selection reason")
    generation = (
        token(field(evidence, "generation"), GENERATORS, "generator")
        if evidence.get("kind") == "exhaustive"
        else evidence.get("generation")
    )
    if requested != (reason == "pinned_configuration") or requested != (generation == "pinned"):
        raise ValueError("v2 pinned result markers disagree with the request")
    if requested:
        if solver != "exhaustive" or evidence.get("kind") != "exhaustive":
            raise ValueError("pinned configuration requires exhaustive evidence")
        require_pinned_result(result, field(request["pinned"], "instance"))
        return "pinned_configuration"
    return "scenario"


def summarize(report: object) -> Summary:
    schema = field(report, "schema")
    if schema == "model-workbench/check/v1":
        if field(report, "diagnostic") is not None:
            raise ValueError("legacy check reported a diagnostic")
        result = field(report, "result")
        verdict = token(field(result, "verdict"), LEGACY_VERDICTS, "verdict").replace("-", "_")
        return Summary(
            verdict,
            "exhaustive",
            "exhaustive",
            work_units(field(field(result, "stats"), "work")),
            legacy_scope(report, result),
        )
    if schema != "model-workbench/check/v2":
        raise ValueError("unsupported check report schema")
    if not isinstance(report, dict) or report.get("status") != "checked" or "diagnostic" in report:
        raise ValueError("v2 check did not return a result")

    result = field(report, "result")
    verdict = token(field(result, "verdict"), VERDICTS, "verdict")
    solver = token(field(field(result, "solver"), "selected"), ENGINES, "solver")
    evidence = field(result, "evidence")
    coverage_scope = v2_scope(report, result, solver, evidence)
    if solver == "owned":
        token(field(evidence, "kind"), {"structural_sat"}, "evidence kind")
        details = field(evidence, "basis")
        basis = token(field(details, "kind"), SAT_BASES, "evidence basis")
        match basis:
            case "checked_contradiction" | "reported_contradiction":
                phase = {
                    "holds": "target",
                    "instance_not_found": "target",
                    "no_admissible_configuration": "facts",
                }.get(verdict)
                consistent = phase is not None and field(details, "phase") == phase
            case "typed_target_witness":
                consistent = verdict in {"instance_found", "violation"}
            case "incomplete":
                consistent = verdict == "cutoff"
            case _:
                consistent = verdict == "unsupported"
        if not consistent:
            raise ValueError("solver evidence disagrees with the verdict")
        budget = field(field(evidence, "work"), "budget")
        token(field(budget, "kind"), {"verified"}, "budget kind")
        return Summary(verdict, solver, basis, work_units(field(budget, "used")), coverage_scope)
    kind = token(field(evidence, "kind"), {"exhaustive", "exhaustive_no_instance"}, "evidence kind")
    if verdict == "unsupported" or (kind == "exhaustive_no_instance") != (
        verdict == "no_admissible_configuration"
    ):
        raise ValueError("exhaustive evidence disagrees with the verdict")
    work = work_units(field(field(evidence, "stats"), "work")) if kind == "exhaustive" else None
    return Summary(verdict, solver, kind, work, coverage_scope)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    try:
        summary = summarize(json.loads(args.report.read_bytes()))
    except (OSError, ValueError) as error:
        print(f"check report: {error}", file=sys.stderr)
        return 2
    print(json.dumps(asdict(summary)))
    return 0


if __name__ == "__main__":
    sys.exit(main())

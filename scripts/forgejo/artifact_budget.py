"""Bound the public CI upload count for a fresh run on one exact ref."""

import argparse
import ast
import re
from pathlib import Path
from typing import Any

import yaml

# The Forgejo evidence broker checks the whole run inventory before downloading.
ARTIFACT_LIMIT = 16
UPLOAD = re.compile(r"(?:https://[^/]+/)?actions/upload-artifact@")


def context_path(node: ast.expr) -> str | None:
    if isinstance(node, ast.Name):
        return node.id
    if isinstance(node, ast.Attribute) and (parent := context_path(node.value)):
        return f"{parent}.{node.attr}"
    return None


def condition(raw: str | None, ref: str, lane: str, possible: dict[str, bool]) -> bool | None:
    """Return unknown for outcomes and outputs of steps that might run."""
    if raw is None:
        return True
    if not isinstance(raw, str):
        raise TypeError(f"unsupported condition: {raw!r}")
    expression = raw.removeprefix("${{").removesuffix("}}").strip()
    # Only the workflow's comparison and Boolean subset is supported. No expression is executed.
    tokens = re.split(r"('[^']*')", expression)
    for index in range(0, len(tokens), 2):
        tokens[index] = tokens[index].replace("&&", " and ").replace("||", " or ")
    try:
        tree = ast.parse("(" + "".join(tokens) + ")", mode="eval")
    except SyntaxError as error:
        raise ValueError(f"unsupported condition: {raw}") from error

    def visit(node: ast.expr) -> bool | None:
        if isinstance(node, ast.BoolOp):
            values = [visit(child) for child in node.values]
            deciding_value = isinstance(node.op, ast.Or)
            if deciding_value in values:
                return deciding_value
            return None if None in values else not deciding_value
        if (
            isinstance(node, ast.Call)
            and context_path(node.func) == "always"
            and not node.args
            and not node.keywords
        ):
            return True
        if isinstance(node, ast.Compare) and len(node.ops) == 1:
            operation = node.ops[0]
            right = node.comparators[0]
            if (
                isinstance(operation, (ast.Eq, ast.NotEq))
                and isinstance(right, ast.Constant)
                and isinstance(right.value, str)
            ):
                path = context_path(node.left)
                expected = str(right.value).casefold()
                if path == "github.ref":
                    equal = ref.casefold() == expected
                elif path == "matrix.lane":
                    equal = lane.casefold() == expected
                elif path and (
                    step := re.fullmatch(r"steps\.([\w-]+)\.(outcome|outputs\.\w+)", path)
                ):
                    producer, field = str(step[1]), str(step[2])
                    if producer not in possible:
                        raise ValueError(f"unknown or later producer {producer!r}: {raw}")
                    if (field == "outcome" and expected in {"success", "failure"}) or (
                        field.startswith("outputs.") and expected == ""
                    ):
                        if possible[producer]:
                            return None
                        equal = field.startswith("outputs.")
                    else:
                        raise ValueError(f"unsupported step comparison: {raw}")
                else:
                    raise ValueError(f"unsupported comparison: {raw}")
                return equal == isinstance(operation, ast.Eq)
        raise ValueError(f"unsupported condition: {raw}")

    return visit(tree.body)


def possible_uploads(workflow: dict[str, Any], ref: str) -> list[str]:
    uploads = []
    for job_name, job in workflow["jobs"].items():
        if "uses" in job:
            raise ValueError(f"cannot count uploads in reusable job {job_name!r}")
        steps = job["steps"]
        if not any(UPLOAD.match(step.get("uses", "")) for step in steps):
            continue
        if condition(job.get("if"), ref, "", {}) is False:
            continue
        strategy = job.get("strategy", {})
        matrix = strategy.get("matrix", {"lane": [""]})
        if (
            not isinstance(matrix, dict)
            or matrix.keys() != {"lane"}
            or not isinstance(matrix["lane"], list)
            or not matrix["lane"]
            or any(not isinstance(lane, str) for lane in matrix["lane"])
        ):
            raise ValueError(f"unsupported matrix in job {job_name!r}")
        for lane in matrix["lane"]:
            possible: dict[str, bool] = {}
            for step in steps:
                upload = UPLOAD.match(step.get("uses", ""))
                step_id = step.get("id")
                if not upload and step_id is None:
                    continue
                may_run = condition(step.get("if"), ref, lane, possible) is not False
                if step_id is not None:
                    if step_id in possible:
                        raise ValueError(f"duplicate step id {step_id!r} in {job_name}")
                    possible[step_id] = may_run
                if upload and may_run:
                    uploads.append(f"{job_name}/{lane}: {step['with']['name']}")
    return uploads


def verify_budget(workflow: dict[str, Any], ref: str) -> int:
    uploads = possible_uploads(workflow, ref)
    if len(uploads) > ARTIFACT_LIMIT:
        inventory = "\n".join(uploads)
        raise ValueError(
            f"{ref} can upload {len(uploads)} artifacts (broker limit {ARTIFACT_LIMIT}). "
            f"Bundle related evidence before qualification.\n{inventory}"
        )
    return len(uploads)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ref", help="Exact Forgejo ref, e.g. refs/heads/main")
    parser.add_argument("--workflow", type=Path, default=Path(".forgejo/workflows/ci.yml"))
    args = parser.parse_args()
    try:
        # BaseLoader retains action keys and does not coerce YAML's "on" key to a boolean.
        workflow = yaml.load(args.workflow.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
        count = verify_budget(workflow, args.ref)
    except (TypeError, ValueError, yaml.YAMLError) as error:
        parser.exit(1, f"{error}\n")
    print(f"{args.ref}: at most {count}/{ARTIFACT_LIMIT} artifacts in one fresh run")


if __name__ == "__main__":
    main()

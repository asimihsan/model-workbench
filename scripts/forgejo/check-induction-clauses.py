#!/usr/bin/env python3
"""Check each ground assignment of the exported obligations against an independent model."""

import argparse
import itertools
import json
from collections.abc import Callable
from dataclasses import dataclass
from importlib import import_module
from pathlib import Path
from typing import cast

z3 = import_module("z3")
Z3_VERSION = "4.15.4"


@dataclass(frozen=True)
class Fixture:
    width: int
    initial: Callable[[tuple[bool, ...]], bool]
    invariant: Callable[[tuple[bool, ...]], bool]
    step: Callable[[tuple[bool, ...], tuple[bool, ...]], tuple[bool, ...] | None] | None
    arity: int = 0


def fire(state: tuple[bool, ...], arguments: tuple[bool, ...]) -> tuple[bool, ...] | None:
    assert not arguments
    armed, _ = state
    return (armed, True) if armed else None


def swap(state: tuple[bool, ...], arguments: tuple[bool, ...]) -> tuple[bool, ...] | None:
    left, right, frozen = state
    (disabled,) = arguments
    return None if disabled else (right, left, frozen)


FIXTURES = {
    "interlock": Fixture(2, lambda s: not any(s), lambda s: not s[1], fire),
    "strengthened_interlock": Fixture(2, lambda s: not any(s), lambda s: not any(s), fire),
    "simultaneous_swap": Fixture(
        3, lambda s: s == (True, False, True), lambda s: (not s[0] or s[1]) == s[2], swap, 1
    ),
    "empty_seed": Fixture(1, lambda s: False, lambda s: s[0], None),
}


def record(value: object) -> dict[str, object]:
    if not isinstance(value, dict) or not all(isinstance(key, str) for key in value):
        raise TypeError("Expected an object in the induction fixture export")
    return cast("dict[str, object]", value)


def entries(value: object) -> list[object]:
    if not isinstance(value, list):
        raise TypeError("Expected an array in the induction fixture export")
    return cast("list[object]", value)


def integer(value: object) -> int:
    if type(value) is not int:
        raise TypeError("Expected an exact integer in the induction fixture export")
    return value


def expected(
    fixture: Fixture, phase: str, state: tuple[bool, ...], arguments: tuple[bool, ...]
) -> bool:
    if phase == "seed":
        return fixture.initial(state)
    if phase == "initial":
        return fixture.initial(state) and not fixture.invariant(state)
    if fixture.step is None:
        raise ValueError("Unexpected preservation obligation")
    target = fixture.step(state, arguments)
    return fixture.invariant(state) and target is not None and not fixture.invariant(target)


def verify_formula(fixture: Fixture, phase: str, row: dict[str, object]) -> int:
    count = integer(row["variables"])
    state_vars = [integer(value) for value in entries(row["source"])]
    argument_vars = [integer(value) for value in entries(row["parameters"])]
    inputs = state_vars + argument_vars
    arity = fixture.arity if phase == "preserve" else 0
    if (
        len(state_vars) != fixture.width
        or len(argument_vars) != arity
        or len(set(inputs)) != len(inputs)
        or not 1 <= count <= 4096
        or any(not 2 <= index <= count for index in inputs)
    ):
        raise ValueError("Invalid variable inventory")
    variables = {index: z3.Bool(f"v{index}") for index in range(1, count + 1)}
    solver = z3.Solver()
    solver.set(timeout=2000)
    clauses = entries(row["clauses"])
    if len(clauses) > 8192:
        raise ValueError("Fixture emitted too many clauses")
    for raw in clauses:
        literals = [integer(value) for value in entries(raw)]
        if any(not 1 <= abs(literal) <= count for literal in literals):
            raise ValueError("Invalid signed literal")
        solver.add(z3.Or(*(variables[n] if n > 0 else z3.Not(variables[-n]) for n in literals)))
    for values in itertools.product((False, True), repeat=len(inputs)):
        assumptions = [
            variables[number] if value else z3.Not(variables[number])
            for number, value in zip(inputs, values, strict=True)
        ]
        actual = solver.check(*assumptions)
        wanted = expected(fixture, phase, values[: fixture.width], values[fixture.width :])
        if actual != (z3.sat if wanted else z3.unsat):
            raise ValueError(f"Z3 got {actual} in {phase} for state and arguments {values}")
    return 1 << len(inputs)


def verify(value: object) -> tuple[int, int]:
    seen = set()
    formulas = assignments = 0
    for entry in entries(value):
        case = record(entry)
        name = case["name"]
        if not isinstance(name, str) or name not in FIXTURES or name in seen:
            raise ValueError("Unknown or repeated oracle fixture")
        seen.add(name)
        fixture = FIXTURES[name]
        required = [("seed", None), ("initial", None)]
        if fixture.step is not None:
            required.append(("preserve", 0))
        rows = [record(row) for row in entries(case["obligations"])]
        if [(row["phase"], row["action"]) for row in rows] != required:
            raise ValueError("Incomplete or incorrectly ordered obligations")
        for (phase, _), row in zip(required, rows, strict=True):
            try:
                assignments += verify_formula(fixture, phase, row)
            except ValueError as error:
                raise ValueError(f"{name}: {error}") from error
            formulas += 1
    if seen != set(FIXTURES):
        raise ValueError("Missing oracle fixtures")
    return formulas, assignments


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("clauses", type=Path)
    args = parser.parse_args()
    if z3.get_version_string() != Z3_VERSION:
        raise ValueError(f"Expected pinned Z3 {Z3_VERSION}, got {z3.get_version_string()}")
    value: object = json.loads(args.clauses.read_bytes())
    formulas, assignments = verify(value)
    print(f"Z3 agreed on all {assignments} assignments across {formulas} induction obligations.")


if __name__ == "__main__":
    main()

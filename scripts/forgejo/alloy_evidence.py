"""Validate completed Alloy 6.2.0 commands against their receipts."""

import re
from collections.abc import Mapping
from typing import NotRequired, TypedDict


class CommandReceipt(TypedDict):
    name: str
    type: str
    solution: NotRequired[list[object]]
    transformPath: NotRequired[str]


class AlloyReceipt(TypedDict):
    solver: str
    repeat: int
    commands: dict[str, CommandReceipt]


def verify_alloy_run(receipt: AlloyReceipt, transcript: str, expected: Mapping[str, bool]) -> None:
    if receipt["solver"] != "sat4j" or receipt["repeat"] != 1:
        raise ValueError("Expected one result per command with SAT4J")
    commands = receipt["commands"]
    if commands.keys() != expected.keys():
        raise ValueError("Alloy receipt does not list the expected commands")
    for name, command in commands.items():
        solutions = command.get("solution", [])
        if (
            command["name"] != name
            or command.get("transformPath")
            or not isinstance(solutions, list)
            or len(solutions) != int(expected[name])
        ):
            raise ValueError(f"Alloy receipt disagreed with the structural control {name}")

    # Alloy may write an empty command record when that command could not
    # be solved. Require its terminal line as well as the receipt entry.
    terminal_text = re.sub(r"[ 0-9]{5}\x08{5}", "", transcript)
    results = re.findall(
        r"^\d+\. +(run|check) +(\w+) +(1/1 +SAT|0 +UNSAT) *$",
        terminal_text,
        flags=re.MULTILINE,
    )
    completed = {name: (kind, status.endswith(" SAT")) for kind, name, status in results}
    expected_results = {
        name: (commands[name]["type"], satisfiable) for name, satisfiable in expected.items()
    }
    if len(results) != len(expected) or completed != expected_results:
        raise ValueError(f"Incomplete or unexpected Alloy terminal results: {completed}")

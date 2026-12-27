"""Check the typed schedule oracle independently of the native trace producer."""

import json
import unittest
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

from replay_records import JsonObject, Oracle, RawBindings, StateValue
from schedule import (
    BOUND,
    INITIAL,
    MODEL,
    STATE_SORTS,
    UNBOUND,
    WORK_LIMIT,
    check,
    digest,
    project,
    typed,
)


def witness_for(oracle: Oracle) -> JsonObject:
    def bindings(state: dict[str, StateValue]) -> RawBindings:
        return [typed(name, sort, state[name]) for name, sort in STATE_SORTS.items()]

    state = INITIAL.copy()
    witness: JsonObject = {"initial": bindings(state), "steps": []}
    for action, changes in oracle:
        state.update(changes)
        witness["steps"].append({"action": action, "arguments": [], "destination": bindings(state)})
    return witness


class ScheduleTest(unittest.TestCase):
    def test_first_divergence_and_fresh_delivery(self) -> None:
        bound = project(witness_for(BOUND), BOUND)["steps"]
        unbound = project(witness_for(UNBOUND), UNBOUND)["steps"]
        self.assertEqual(bound[:7], unbound[:7])
        self.assertEqual(bound[7]["action"], "receiveOriginalAck")
        self.assertEqual(unbound[7]["action"], "receiveOriginalAck")
        self.assertNotEqual(bound[7]["state"], unbound[7]["state"])
        self.assertEqual(
            [step["action"] for step in bound[8:]],
            [
                "confirmFirst",
                "replaySecond",
                "confirmSecond",
            ],
        )

    def test_reject_changed_order_and_each_omitted_typed_field(self) -> None:
        witness = witness_for(BOUND)
        swapped = deepcopy(witness)
        swapped["steps"][3], swapped["steps"][4] = swapped["steps"][4], swapped["steps"][3]
        with self.assertRaisesRegex(ValueError, "call at step 4"):
            project(swapped, BOUND)
        for position, step in enumerate(witness["steps"]):
            for field, binding in enumerate(step["destination"]):
                with self.subTest(position=position, variable=binding["name"]):
                    invalid = deepcopy(witness)
                    invalid["steps"][position]["destination"].pop(field)
                    with self.assertRaisesRegex(
                        ValueError, f"typed checkpoint at state {position + 1}"
                    ):
                        project(invalid, BOUND)

    def test_reject_changed_atom_sort_even_when_text_matches(self) -> None:
        witness = witness_for(UNBOUND)
        witness["steps"][7]["destination"][1]["value"]["value"]["sort"] = "Process"
        with self.assertRaisesRegex(ValueError, "typed checkpoint at state 8"):
            project(witness, UNBOUND)

    def test_reject_numeric_boolean_even_when_value_compares_equal(self) -> None:
        witness = witness_for(BOUND)
        fields = {binding["name"]: binding for binding in witness["steps"][0]["destination"]}
        fields["oldAckPending"]["value"]["value"] = 1
        with self.assertRaisesRegex(ValueError, "Boolean value at state 1"):
            project(witness, BOUND)

    def test_reject_holding_receipt_for_different_policy(self) -> None:
        receipt = {
            "schema": "model-workbench/check/v1",
            "engine": {"revision": "revision"},
            "source_sha256": digest(MODEL.read_bytes()),
            "diagnostic": None,
            "request": {
                "scenario": "Bound",
                "property": "CursorWithinReplay",
                "options": {"work_limit": WORK_LIMIT},
            },
            "result": {
                "selection": {
                    "model": "ReplayIdentity",
                    "scenario": "Bound",
                    "property": "CursorWithinReplay",
                    "bindings": [typed("policy", "Policy", "IgnoreGeneration")],
                },
                "verdict": "holds",
                "expectation": "holds",
                "judgement": "met",
            },
        }
        with (
            patch("schedule.native", return_value=json.dumps(receipt).encode()),
            self.assertRaisesRegex(ValueError, "Unexpected native check receipt"),
        ):
            check(
                Path("stub-workbench"),
                MODEL,
                "revision",
                "Bound",
                "CursorWithinReplay",
                "holds",
                "MatchGeneration",
            )

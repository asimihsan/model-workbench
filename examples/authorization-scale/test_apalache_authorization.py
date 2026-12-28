# SPDX-License-Identifier: MPL-2.0
"""Exercise the symbolic result and witness checks independently of the solver."""

import copy
import unittest
from typing import Any

from check_apalache import CROSS, JOINT, Case, bounded_result
from check_tlc import Query, constant_bindings
from generate import LEVELS, Scope, near_small
from verify_apalache_trace import verify_witness


def ordinal(value: int) -> dict[str, str]:
    return {"#bigint": str(value)}


def trace_for(query: Query, scope: Scope = LEVELS["small"]) -> dict[str, Any]:
    constants = {
        name: ordinal(value) if type(value) is int else value
        for name, value in constant_bindings(scope, query).items()
    }
    empty: dict[str, Any] = {"invitations": [], "grants": [], "delegated": [], "reviewed": []}
    issue = empty | {"invitations": [{"#tup": [ordinal(1), ordinal(0), "pending"]}]}
    accept = empty | {"invitations": [{"#tup": [ordinal(1), ordinal(0), "member"]}]}
    states = [empty, issue, accept]
    if query == CROSS:
        states.append(accept | {"grants": [[ordinal(1), ordinal(1), ordinal(0)]]})
    else:
        approval = [ordinal(1), ordinal(0)]
        delegates = accept | {"delegated": approval}
        both = delegates | {"reviewed": approval}
        states += [delegates, both, both | {"grants": [[ordinal(1), ordinal(0), ordinal(1)]]}]
    return {
        "vars": list(empty),
        "states": [
            copy.deepcopy(row | constants | {"#meta": {"index": i}}) for i, row in enumerate(states)
        ],
    }


class BoundedAuthorizationTests(unittest.TestCase):
    def test_no_error_is_bound_to_the_exact_completed_depth(self) -> None:
        log = (
            "  > Using init predicate(s) Init from the TLC config I@00:00\n"
            "  > Using next predicate(s) Next from the TLC config I@00:00\n"
            "  > Using inv predicate(s) NoUnexpectedAdmin from the TLC config I@00:00\n"
            "Using CHECK_DEADLOCK=false from the TLC configuration. W@00:00\n"
            "The outcome is: NoError I@00:00\n"
            "Checker reports no error up to computation length 4 I@00:00\n"
            "EXITCODE: OK\n"
        )
        self.assertEqual(bounded_result(log, 0, Case(JOINT, 4)), "no_counterexample_within_bound")
        for code, length in ((0, 5), (1, 4)):
            with self.subTest(code=code, length=length), self.assertRaises(ValueError):
                bounded_result(log, code, Case(JOINT, length))
        with self.assertRaises(ValueError):
            bounded_result(log.removesuffix("EXITCODE: OK\n"), 0, Case(JOINT, 4))
        with self.assertRaisesRegex(ValueError, "configured query"):
            bounded_result(log, 0, Case(CROSS, 4))
        with self.assertRaisesRegex(ValueError, "terminal result"):
            bounded_result(log + "The outcome is: Error I@00:00\n", 0, Case(JOINT, 4))

    def test_cross_workspace_needs_different_home_and_stable_bindings(self) -> None:
        trace = trace_for(CROSS)
        self.assertEqual(
            verify_witness(trace, LEVELS["small"], CROSS), ("issue", "accept", "grantOrdinary")
        )
        trace["states"][-1]["grants"][0][1] = ordinal(0)
        with self.assertRaisesRegex(ValueError, "outside the invitation workspace"):
            verify_witness(trace, LEVELS["small"], CROSS)
        trace = trace_for(CROSS)
        trace["states"][1]["OrdinaryGrant"] = 1
        with self.assertRaisesRegex(ValueError, "scope or policy"):
            verify_witness(trace, LEVELS["small"], CROSS)

    def test_cross_workspace_is_checked_against_the_configured_channel_homes(self) -> None:
        cases = near_small()
        fixed = cases["small-plus-workspaces-fixed-homes"]
        spread = cases["small-plus-workspaces-spread-homes"]
        trace = trace_for(CROSS, spread)
        trace["states"][-1]["grants"][0][1] = ordinal(2)
        self.assertEqual(verify_witness(trace, spread, CROSS), ("issue", "accept", "grantOrdinary"))
        with self.assertRaisesRegex(ValueError, "scope or policy"):
            verify_witness(trace, fixed, CROSS)
        for step in trace["states"]:
            step["HomeWorkspaceCount"] = ordinal(2)
        with self.assertRaisesRegex(ValueError, "outside the invitation workspace"):
            verify_witness(trace, fixed, CROSS)

    def test_joint_witness_cannot_reuse_approval_for_another_channel(self) -> None:
        trace = trace_for(JOINT)
        self.assertEqual(
            verify_witness(trace, LEVELS["small"], JOINT),
            ("issue", "accept", "delegate", "review", "promote"),
        )
        trace["states"][3]["delegated"][1] = ordinal(1)
        with self.assertRaisesRegex(ValueError, "first approval"):
            verify_witness(trace, LEVELS["small"], JOINT)

    def test_joint_witness_can_record_review_before_delegation(self) -> None:
        trace = trace_for(JOINT)
        state = trace["states"][3]
        state["reviewed"], state["delegated"] = state["delegated"], state["reviewed"]
        self.assertEqual(
            verify_witness(trace, LEVELS["small"], JOINT),
            ("issue", "accept", "review", "delegate", "promote"),
        )

    def test_empty_objects_cannot_stand_in_for_sequences(self) -> None:
        for field in ("invitations", "grants", "delegated", "reviewed"):
            with self.subTest(field=field):
                trace = trace_for(CROSS)
                trace["states"][0][field] = {}
                with self.assertRaisesRegex(ValueError, "Apalache sequence"):
                    verify_witness(trace, LEVELS["small"], CROSS)

    def test_invitation_tuple_shape_is_checked(self) -> None:
        trace = trace_for(CROSS)
        trace["states"][1]["invitations"][0]["extra"] = True
        with self.assertRaisesRegex(ValueError, "invitation tuple"):
            verify_witness(trace, LEVELS["small"], CROSS)


if __name__ == "__main__":
    unittest.main()

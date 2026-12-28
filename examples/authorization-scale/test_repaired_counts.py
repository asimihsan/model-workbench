# SPDX-License-Identifier: MPL-2.0
"""Compare the analytical oracle with exact independent exploration receipts."""

from unittest import TestCase

from compare_performance import graph
from generate import LEVELS, axes
from repaired_counts import repaired_counts


class RepairedCountsTest(TestCase):
    def test_matches_completed_workbench_and_tlc_graphs(self) -> None:
        scopes = LEVELS | axes()
        for name, expected in (
            ("tiny", (93, 144)),
            ("users-3", (4113, 9696)),
            ("workspaces-2", (515, 1100)),
            ("small", (40325, 96426)),
            ("medium", (379771, 909696)),
        ):
            with self.subTest(scope=name):
                self.assertEqual(repaired_counts(scopes[name]), expected)

    def test_matching_counts_do_not_turn_a_cutoff_into_exhaustion(self) -> None:
        states, transitions = repaired_counts(LEVELS["medium"])
        report = {"outcome": "work_cutoff", "states": states, "transitions": transitions}
        self.assertIsNone(graph("workbench", report))
        self.assertEqual(graph("workbench", report | {"outcome": "holds"}), (states, transitions))

        tlc = {
            "outcome": "wall_cutoff",
            "distinct_states": states,
            "states_generated": transitions + 1,
        }
        self.assertIsNone(graph("tlc", tlc))
        self.assertEqual(graph("tlc", tlc | {"outcome": "holds"}), (states, transitions))

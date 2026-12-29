# SPDX-License-Identifier: MPL-2.0
"""Compare the analytical oracle with exact independent exploration receipts."""

from unittest import TestCase

from check_tlc import QUERIES, configuration
from compare_performance import graph
from generate import LEVELS, Scope, named_scopes, near_small, source_for
from repaired_counts import repaired_class_counts, repaired_counts


class RepairedCountsTest(TestCase):
    def test_matches_completed_workbench_and_tlc_graphs(self) -> None:
        scopes = named_scopes()
        for name, expected in (
            ("tiny", (93, 144)),
            ("users-3", (4113, 9696)),
            ("workspaces-2", (515, 1100)),
            ("small", (40325, 96426)),
            ("medium", (379771, 909696)),
            ("small-plus-users", (102307, 245223)),
            ("small-plus-channels", (89169, 214704)),
            ("small-plus-roles", (88835, 213156)),
        ):
            with self.subTest(scope=name):
                self.assertEqual(repaired_counts(scopes[name]), expected)

    def test_projected_class_counts_agree_with_explicit_permutations(self) -> None:
        for level, expected in (
            ("tiny", (13, 32)),
            ("small", (1_573, 6_862)),
            ("medium", (4_145, 18_695)),
            ("large", (9_265, 45_312)),
            ("stress", (17_729, 95_414)),
        ):
            with self.subTest(scope=level):
                self.assertEqual(repaired_class_counts(LEVELS[level]), expected)

    def test_workspace_growth_can_preserve_the_channel_assignments(self) -> None:
        cases = near_small()
        fixed = cases["small-plus-workspaces-fixed-homes"]
        spread = cases["small-plus-workspaces-spread-homes"]
        small = LEVELS["small"]
        self.assertEqual(
            source_for(fixed),
            source_for(small).replace(
                "enum Workspace { space0, space1 }", "enum Workspace { space0, space1, space2 }"
            ),
        )
        self.assertEqual(
            source_for(spread), source_for(fixed).replace("channel2: space0", "channel2: space2")
        )
        self.assertIn("HomeWorkspaceCount = 2\n", configuration(fixed, QUERIES[0]))
        self.assertIn("HomeWorkspaceCount = 3\n", configuration(spread, QUERIES[0]))
        self.assertEqual(fixed.record(), spread.record() | {"home_workspaces": 2})
        self.assertEqual(repaired_counts(fixed), (51565, 124274))
        self.assertEqual(repaired_counts(spread), (22453, 50814))
        for invalid in (0, 4):
            with self.assertRaises(ValueError):
                Scope(3, 3, 3, 3, home_workspaces=invalid)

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

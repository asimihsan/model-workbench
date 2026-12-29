# SPDX-License-Identifier: MPL-2.0

from collections import Counter
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from compare_safety_batch import (
    CONJUNCTION,
    PROJECTED_SCHEMA,
    PROPERTIES,
    SMALL_PROJECTED_GRAPH,
    Arm,
    Campaign,
    schedule,
    source_for_scope,
    validate_report,
)


class SafetyBatchTests(TestCase):
    def test_schedule_rotates_property_composition_and_batch_size(self) -> None:
        orders = set()
        singles: Counter[str] = Counter()
        for trial in range(6):
            selections = [names for names in schedule(trial) if names != CONJUNCTION]
            orders.add(tuple(map(len, selections)))
            singles.update(next(names for names in selections if len(names) == 1))
            assert all(
                names == tuple(name for name in PROPERTIES if name in names) for names in selections
            )
        self.assertEqual(len(orders), 6)
        self.assertEqual(singles, dict.fromkeys(PROPERTIES, 2))

    def test_generated_scope_adds_exactly_the_safety_checks_in_source_order(self) -> None:
        for scope in ("tiny", "small"):
            source = source_for_scope(scope)
            declarations = [f"check {name} in Repaired expect holds" for name in PROPERTIES]
            self.assertTrue(all(source.count(declaration) == 1 for declaration in declarations))
            positions = [source.index(declaration) for declaration in declarations]
            self.assertEqual(positions, sorted(positions))

    def test_projected_batch_requires_a_single_complete_certified_walk(self) -> None:
        path = Path(".")
        campaign = Campaign(path, "revision", 1_000_000, 10, 786432)
        arm = Arm(path / "lab", False, "projected-shared")
        report = {
            "schema": PROJECTED_SCHEMA,
            "build_revision": campaign.revision,
            "source_sha256": "source",
            "mode": arm.fixed_mode,
            "phase_events": False,
            "work_limit": str(campaign.work),
            "setup_ns": "10",
            "check_ns": "100",
            "rows": [
                {
                    "query": {
                        "property": name,
                        "scenario": "Repaired",
                        "kind": "invariant",
                        "expectation": "holds",
                    },
                    "result": {
                        "states": "2937",
                        "named_edges": "12772",
                        "work": "900000",
                        "analysis_work": "4000",
                        "replay_work": "0",
                        "outcome": "holds",
                        "cutoff": None,
                        "witness_actions": None,
                    },
                }
                for name in PROPERTIES
            ],
            "traversals": [{"requests": [0, 1, 2], "work": "500000", "named_edges": "12772"}],
        }
        self.assertEqual(
            tuple(
                validate_report(report, campaign, arm, "source", PROPERTIES, SMALL_PROJECTED_GRAPH)
            ),
            PROPERTIES,
        )
        for change in (
            {"traversals": []},
            {"traversals": [{"requests": [0, 1], "work": "500000", "named_edges": "12772"}]},
            {"rows": report["rows"][:2]},
        ):
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_report(
                    report | change, campaign, arm, "source", PROPERTIES, SMALL_PROJECTED_GRAPH
                )

    def test_retained_reports_distinguish_exhaustion_and_cutoff(self) -> None:
        with TemporaryDirectory() as directory:
            path = Path(directory)
            campaign = Campaign(path, "revision", 100, 10, 100)
            arm = Arm(path / "lab", False)
            prop = PROPERTIES[0]
            stats = {
                "outcome": "holds",
                "trace": None,
                "work": "100",
                "structural_work": "10",
                "transition_work": "90",
                "candidates_started": "1",
                "states": "93",
                "named_edges": "144",
                "admissible_instances": "1",
            }
            report = {
                "schema": "model-workbench-lab/independent-safety-batch/v1",
                "build_revision": "revision",
                "source_sha256": "digest",
                "phase_events": False,
                "work_limit": "100",
                "setup_ns": "1",
                "preparation": {"phases": {}},
                "rows": [
                    {
                        "query": {
                            "scenario": "Repaired",
                            "kind": "invariant",
                            "expectation": "holds",
                            "property": prop,
                        },
                        "result": stats,
                        "check_ns": "10",
                    }
                ],
            }
            self.assertEqual(
                validate_report(report, campaign, arm, "digest", (prop,), (93, 144)), {prop: stats}
            )
            stats["work"] = "099"
            with self.assertRaisesRegex(ValueError, "canonical"):
                validate_report(report, campaign, arm, "digest", (prop,), (93, 144))
            stats["work"] = "99"
            with self.assertRaisesRegex(ValueError, "accounting"):
                validate_report(report, campaign, arm, "digest", (prop,), (93, 144))
            stats["work"] = "100"
            stats["states"] = "92"
            with self.assertRaisesRegex(ValueError, "independent oracle"):
                validate_report(report, campaign, arm, "digest", (prop,), (93, 144))
            stats["outcome"] = "cutoff"
            self.assertEqual(
                validate_report(report, campaign, arm, "digest", (prop,), (93, 144)), {prop: stats}
            )

    def test_fixed_arm_rejects_repeated_expansions_and_bad_physical_counts(self) -> None:
        campaign = Campaign(Path("."), "revision", 100, 10, 100)
        arm = Arm(Path("lab"), True, "shared")
        phase = {"calls": "1", "inclusive_ns": "50", "exclusive_ns": "25"}
        properties = PROPERTIES[:2]
        stats = {
            "outcome": "holds",
            "witness": None,
            "work": "100",
            "states": "93",
            "named_edges": "144",
        }
        phases = {
            "Elaborate": phase | {"calls": "2"},
            "Initialization": phase,
            "Successors": phase | {"calls": "93"},
        }
        report = {
            "schema": "model-workbench-lab/fixed-safety-batch/v1",
            "mode": "shared",
            "build_revision": "revision",
            "source_sha256": "digest",
            "phase_events": True,
            "work_limit": "100",
            "setup_ns": "100",
            "preparation": {
                "enabled": True,
                "balanced": True,
                "errors": [],
                "phases": {"Parse": phase},
            },
            "check_ns": "500",
            "phases": {"enabled": True, "balanced": True, "errors": [], "phases": phases},
            "traversal": {"work": "80", "named_edges": "144"},
            "rows": [
                {
                    "query": {
                        "scenario": "Repaired",
                        "kind": "invariant",
                        "expectation": "holds",
                        "property": prop,
                    },
                    "result": stats,
                }
                for prop in properties
            ],
        }
        self.assertEqual(
            validate_report(report, campaign, arm, "digest", properties, (93, 144)),
            dict.fromkeys(properties, stats),
        )
        report["mode"] = "isolated"
        with self.assertRaisesRegex(ValueError, "different execution mode"):
            validate_report(report, campaign, arm, "digest", properties, (93, 144))
        report["mode"] = "shared"
        report["traversal"] = {"work": "0", "named_edges": "144"}
        with self.assertRaisesRegex(ValueError, "inconsistent exhausted work"):
            validate_report(report, campaign, arm, "digest", properties, (93, 144))
        report["traversal"] = {"work": "101", "named_edges": "144"}
        with self.assertRaisesRegex(ValueError, "physical traversal"):
            validate_report(report, campaign, arm, "digest", properties, (93, 144))
        report["traversal"] = {"work": "80", "named_edges": "144"}
        phases["Successors"]["calls"] = "186"
        with self.assertRaisesRegex(ValueError, "visited a different number"):
            validate_report(report, campaign, arm, "digest", properties, (93, 144))

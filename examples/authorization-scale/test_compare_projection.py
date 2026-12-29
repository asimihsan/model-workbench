# SPDX-License-Identifier: MPL-2.0
"""Verify campaign receipts before interpreting performance measurements."""

import argparse
import hashlib
import subprocess
import unittest
from dataclasses import replace
from pathlib import Path
from tempfile import TemporaryDirectory

from compare_projection import (
    CLASS_DELTA,
    CLASS_MEMBERSHIP,
    CLASS_PREFIX,
    EMPTY_CACHE,
    INDEXED_CACHE,
    PLAIN_CACHE,
    PLAIN_DELTA,
    SCHEMA,
    Request,
    RetentionLimits,
    frozen_product_source,
    validate,
    validate_membership_pair,
    validate_replay_boundary,
)
from projection_activation import INDEX_CACHE_SCOPE, verify_indexed_pair_activity

REQUEST = Request("f" * 40, "d" * 64, "tiny", "Repaired", "AuthorizationSafe", 1000)


def row(mode: str, request: Request = REQUEST) -> dict[str, object]:
    return {
        "schema": SCHEMA,
        "revision": request.revision,
        "source_sha256": request.source_sha256,
        "mode": mode,
        "scenario": request.scenario,
        "property": request.property,
        "limit": str(request.limit),
        "phase_events": False,
        "count_basis": "labeled" if mode == "ordinary" else "representative",
        "outcome": "holds",
        "cutoff": None,
        "states": "93" if mode == "ordinary" else "13",
        "generated_named_edges": "144" if mode == "ordinary" else "32",
        "work": "900",
        "search_work": "900",
        "analysis_work": None if mode == "ordinary" else "50",
        "replay_work": "0",
        "witness_depth": None,
    }


class ProjectionReceipt(unittest.TestCase):
    def test_exhaustion_uses_independent_count_basis(self) -> None:
        for mode in ("ordinary", "projected"):
            receipt = row(mode)
            with self.subTest(mode=mode):
                self.assertEqual(validate(mode, REQUEST, receipt).outcome, "holds")
                for changed in (
                    {"states": "1"},
                    {"generated_named_edges": "1"},
                    {"work": "901"},
                    {"search_work": "1001"},
                    {"phase_events": True},
                    {"source_sha256": "e" * 64},
                ):
                    with self.assertRaises(ValueError):
                        validate(mode, REQUEST, receipt | changed)

    def test_empty_cache_receipt_must_fit_the_same_certified_search(self) -> None:
        request = Request(
            "f" * 40, "d" * 64, "medium", "Repaired", "AuthorizationSafe", 500_000_000
        )
        baseline = row("projected-classes", request) | {
            "states": "4145",
            "generated_named_edges": "18695",
            "work": "71926318",
            "search_work": "71926318",
            "analysis_work": "62725",
            "atom_classes": [["User", ["U2", "U3"]], ["Role", ["Viewer", "Role2", "Role3"]]],
        }
        cache = {
            "hits": "100",
            "charged_work": "100000",
            "retained_keys": "30",
            "retained_ordinals": "120",
        }
        receipt = baseline | {"mode": EMPTY_CACHE, "empty_cache": cache}
        self.assertEqual(
            validate(EMPTY_CACHE, request, receipt),
            validate("projected-classes", request, baseline),
        )
        with self.assertRaisesRegex(ValueError, "matched retention campaign"):
            validate(
                EMPTY_CACHE,
                request,
                receipt | {"empty_cache_limits": {"keys": "0", "ordinals": "0"}},
            )
        for invalid in [
            None,
            cache | {"retained_keys": "16385"},
            cache | {"retained_ordinals": "1048577"},
            cache | {"retained_ordinals": "121"},
            cache | {"charged_work": "71926318"},
            cache | {"charged_work": "0"},
            cache | {"hits": "0"},
            cache | {"hits": "41451", "charged_work": "1000000"},
            dict.fromkeys(cache, "0"),
            cache | {"retained_keys": "0"},
        ]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                validate(EMPTY_CACHE, request, receipt | {"empty_cache": invalid})
        with self.assertRaises(ValueError):
            validate("projected-classes", request, baseline | {"empty_cache": cache})
        with self.assertRaisesRegex(ValueError, "empty-cache accounting"):
            validate(EMPTY_CACHE, request, receipt | {"search_work": "400000", "work": "400000"})

    def test_explicit_retention_caps_require_exact_echo_and_bound_both_axes(self) -> None:
        request = Request(
            "f" * 40, "d" * 64, "medium", "Repaired", "AuthorizationSafe", 500_000_000
        )
        baseline = row("projected-classes", request) | {
            "states": "4145",
            "generated_named_edges": "18695",
            "work": "71926318",
            "search_work": "71926318",
            "analysis_work": "62725",
            "atom_classes": [["User", ["U2", "U3"]], ["Role", ["Viewer", "Role2", "Role3"]]],
        }
        cache = {
            "hits": "100",
            "charged_work": "100000",
            "retained_keys": "30",
            "retained_ordinals": "120",
        }
        oracle = validate("projected-classes", request, baseline)
        for limits, counters in [
            (RetentionLimits(0, 0), dict.fromkeys(cache, "0")),
            (RetentionLimits(2048, 256), cache),
        ]:
            receipt = baseline | {
                "mode": EMPTY_CACHE,
                "empty_cache": counters,
                "empty_cache_limits": limits.receipt(),
            }
            self.assertEqual(validate(EMPTY_CACHE, request, receipt, cache_limits=limits), oracle)
            with self.assertRaisesRegex(ValueError, "limits differ"):
                validate(
                    EMPTY_CACHE,
                    request,
                    receipt | {"empty_cache_limits": RetentionLimits(2048, 8192).receipt()},
                    cache_limits=limits,
                )
            for invalid in [
                counters | {"retained_keys": str(limits.keys + 1)},
                counters | {"retained_ordinals": str(limits.ordinals + 1)},
            ]:
                with (
                    self.subTest(invalid=invalid),
                    self.assertRaisesRegex(ValueError, "storage bounds"),
                ):
                    validate(
                        EMPTY_CACHE,
                        request,
                        receipt | {"empty_cache": invalid},
                        cache_limits=limits,
                    )

    def test_retention_input_is_bounded_before_invoking_the_lab(self) -> None:
        self.assertEqual(RetentionLimits.parse("2048,256"), RetentionLimits(2048, 256))
        for text in ("-1,0", "1,+2", "1,2,3", "1", "16385,0", "0,1048577"):
            with self.subTest(text=text), self.assertRaises(argparse.ArgumentTypeError):
                RetentionLimits.parse(text)

    def test_membership_campaign_requires_reduction_and_qualifies_fallback(self) -> None:
        request = Request(
            "f" * 40, "d" * 64, "medium", "Repaired", "AuthorizationSafe", 500_000_000
        )
        baseline = row(CLASS_PREFIX, request) | {
            "states": "4145",
            "generated_named_edges": "18695",
            "work": "71926318",
            "search_work": "71926318",
            "analysis_work": "62725",
            "atom_classes": [["User", ["U2", "U3"]], ["Role", ["Viewer", "Role2", "Role3"]]],
            "binding_candidates": "680000",
            "prefix_rejections": "25000",
        }
        original = validate(CLASS_PREFIX, request, baseline)
        indexed = baseline | {"mode": CLASS_MEMBERSHIP, "binding_candidates": "535830"}
        result = validate(CLASS_MEMBERSHIP, request, indexed)
        validate_membership_pair(original, result, request.scope)
        with self.assertRaisesRegex(ValueError, "exact invitation binding count"):
            validate_membership_pair(original, original, request.scope)
        for count in ("535829", "535831", "520000"):
            wrong = validate(CLASS_MEMBERSHIP, request, indexed | {"binding_candidates": count})
            with (
                self.subTest(count=count),
                self.assertRaisesRegex(ValueError, "exact invitation binding count"),
            ):
                validate_membership_pair(original, wrong, request.scope)

        approval = Request(
            "f" * 40,
            "d" * 64,
            "approval-membership",
            "Review",
            "RecordedMatchesEndorsement",
            500_000_000,
        )
        fallback = row(CLASS_PREFIX, approval) | {
            "states": "5",
            "generated_named_edges": "6",
            "binding_candidates": "14",
            "prefix_rejections": "5",
            "atom_classes": [["Reviewer", ["FirstReviewer", "SecondReviewer"]]],
        }
        reference = validate(CLASS_PREFIX, approval, fallback)
        candidate = validate(CLASS_MEMBERSHIP, approval, fallback | {"mode": CLASS_MEMBERSHIP})
        validate_membership_pair(reference, candidate, approval.scope)
        with self.assertRaisesRegex(ValueError, "fallback"):
            validate_membership_pair(
                reference, replace(candidate, binding_candidates=15), approval.scope
            )

    def test_indexed_empty_cache_preserves_independently_counted_approval_evidence(self) -> None:
        request = replace(
            REQUEST,
            scope="approval-membership",
            scenario="Review",
            property="RecordedMatchesEndorsement",
        )
        baseline = row(CLASS_MEMBERSHIP, request) | {
            "states": "5",
            "generated_named_edges": "6",
            "binding_candidates": "14",
            "prefix_rejections": "5",
            "atom_classes": [["Reviewer", ["FirstReviewer", "SecondReviewer"]]],
        }
        cache = {"hits": "4", "charged_work": "40", "retained_keys": "3", "retained_ordinals": "5"}
        indexed = baseline | {"mode": INDEXED_CACHE, "empty_cache": cache}
        expected = validate(CLASS_MEMBERSHIP, request, baseline)
        self.assertEqual(validate(INDEXED_CACHE, request, indexed), expected)
        for broken in (
            {"empty_cache": None},
            {"empty_cache": cache | {"hits": "3"}},
            {"empty_cache": cache | {"retained_ordinals": "6"}},
            {"binding_candidates": "15"},
            {"prefix_rejections": "4"},
        ):
            with self.subTest(broken=broken), self.assertRaises(ValueError):
                validate(INDEXED_CACHE, request, indexed | broken)

        limits = RetentionLimits(0, 0)
        disabled = indexed | {
            "empty_cache_limits": limits.receipt(),
            "empty_cache": dict.fromkeys(cache, "0"),
        }
        self.assertEqual(validate(INDEXED_CACHE, request, disabled, cache_limits=limits), expected)
        with self.assertRaisesRegex(ValueError, "accounting"):
            validate(INDEXED_CACHE, request, disabled | {"empty_cache": cache}, cache_limits=limits)

    def test_positive_index_control_requires_both_algorithms_and_exact_caps(self) -> None:
        request = replace(
            REQUEST,
            scope=INDEX_CACHE_SCOPE,
            scenario="Queued",
            property="DeliveryRequiresTicket",
        )
        starts = {"enumerate": "0", "prefix": "0", "membership": "4"}
        bindings = {
            "requested": "membership",
            "planned_actions": {"enumerate": "0", "prefix": "0", "membership": "2"},
            "started_groups": starts,
        }
        limits = RetentionLimits(16, 0)
        member = row(CLASS_MEMBERSHIP, request) | {
            "states": "2",
            "generated_named_edges": "2",
            "binding_candidates": "2",
            "prefix_rejections": "0",
            "atom_classes": [["Peer", ["First", "Second"]]],
            "binding_execution": bindings,
        }
        cache = {"hits": "1", "charged_work": "4", "retained_keys": "1", "retained_ordinals": "1"}
        execution = {
            "requested": "empty_groups",
            "availability": {
                "status": "ready",
                "eligible_actions": "2",
                "retention_disabled": False,
            },
            "retention_limited_groups": "0",
        }
        indexed = member | {
            "mode": INDEXED_CACHE,
            "binding_execution": bindings | {"started_groups": starts | {"membership": "3"}},
            "cache_execution": execution,
            "empty_cache": cache,
        }
        expected = validate(CLASS_MEMBERSHIP, request, member)
        self.assertEqual(validate(INDEXED_CACHE, request, indexed), expected)
        wrong = [
            {"binding_execution": bindings},
            {"binding_execution": None},
            {"cache_execution": execution | {"retention_limited_groups": "1"}},
            {"cache_execution": None},
            {"empty_cache": cache | {"retained_ordinals": "0"}},
            {"empty_cache": cache | {"charged_work": "850"}},
            {
                "cache_execution": execution
                | {
                    "availability": {
                        "status": "ready",
                        "eligible_actions": "2",
                        "retention_disabled": 0,
                    },
                }
            },
        ]
        for changed in wrong:
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                validate(INDEXED_CACHE, request, indexed | changed)
        capped = indexed | {
            "binding_execution": bindings,
            "empty_cache_limits": limits.receipt(),
            "cache_execution": execution | {"retention_limited_groups": "2"},
            "empty_cache": dict.fromkeys(cache, "0"),
        }
        self.assertEqual(validate(INDEXED_CACHE, request, capped, cache_limits=limits), expected)
        with self.assertRaisesRegex(ValueError, "availability or retention"):
            validate(
                INDEXED_CACHE, request, capped | {"cache_execution": execution}, cache_limits=limits
            )
        zero = RetentionLimits(0, 0)
        disabled = capped | {
            "empty_cache_limits": zero.receipt(),
            "cache_execution": execution
            | {
                "availability": {
                    "status": "ready",
                    "eligible_actions": "2",
                    "retention_disabled": True,
                },
            },
        }
        self.assertEqual(validate(INDEXED_CACHE, request, disabled, cache_limits=zero), expected)

    def test_generated_indexed_pairs_cannot_silently_fall_back(self) -> None:
        planned = {"enumerate": "3", "prefix": "4", "membership": "3"}
        started = {"enumerate": "6", "prefix": "8", "membership": "6"}
        evidence = {
            "requested": "membership",
            "planned_actions": planned,
            "started_groups": started,
        }
        baseline = {"binding_execution": evidence}
        verify_indexed_pair_activity(
            baseline, states=2, indexed_actions=3, actions=10, cached=False
        )

        cached = {
            "binding_execution": evidence | {"started_groups": started | {"membership": "5"}},
            "empty_cache": {"hits": "1"},
        }
        verify_indexed_pair_activity(cached, states=2, indexed_actions=3, actions=10, cached=True)
        with self.assertRaisesRegex(ValueError, "lacks binding execution evidence"):
            verify_indexed_pair_activity({}, states=2, indexed_actions=3, actions=10, cached=True)

        fallback = {
            "binding_execution": evidence
            | {
                "planned_actions": planned | {"enumerate": "6", "membership": "0"},
                "started_groups": started | {"enumerate": "12", "membership": "0"},
            },
            "empty_cache": {"hits": "0"},
        }
        wrong_starts = cached | {
            "binding_execution": evidence
            | {
                "started_groups": started | {"prefix": "6", "membership": "7"},
            }
        }
        for invalid in (fallback, cached | {"empty_cache": {"hits": "2"}}, wrong_starts):
            with (
                self.subTest(invalid=invalid),
                self.assertRaisesRegex(ValueError, "independent action inventory"),
            ):
                verify_indexed_pair_activity(
                    invalid, states=2, indexed_actions=3, actions=10, cached=True
                )

    def test_indexed_replay_cutoff_requires_the_exact_completed_search(self) -> None:
        request = replace(
            REQUEST, scope="small", scenario="JointPromotion", property="NoUnexpectedAdmin"
        )
        cache = {"hits": "4", "charged_work": "40", "retained_keys": "3", "retained_ordinals": "5"}
        completed = row(INDEXED_CACHE, request) | {
            "outcome": "violation",
            "witness_depth": 5,
            "witness_actions": ["issue", "accept", "delegate", "review", "promote"],
            "states": "20",
            "generated_named_edges": "48",
            "binding_candidates": "60",
            "prefix_rejections": "12",
            "atom_classes": [["Role", ["Viewer", "Role2"]]],
            "search_work": "890",
            "replay_work": "10",
            "empty_cache": cache,
        }
        cutoff_request = replace(request, limit=899)
        stopped = completed | {
            "limit": "899",
            "outcome": "cutoff",
            "work": "899",
            "cutoff": "replay",
            "witness_depth": None,
            "replay_work": "9",
        }
        del stopped["witness_actions"]
        validate_replay_boundary(INDEXED_CACHE, cutoff_request, completed, stopped, None)
        for broken in (
            {"states": "21"},
            {"generated_named_edges": "47"},
            {"binding_candidates": "61"},
            {"prefix_rejections": "11"},
            {"work": "898", "replay_work": "8"},
            {"search_work": "891", "replay_work": "8"},
            {"empty_cache": cache | {"hits": "3"}},
        ):
            with (
                self.subTest(broken=broken),
                self.assertRaisesRegex(ValueError, "disagrees with its completed witness"),
            ):
                validate_replay_boundary(
                    INDEXED_CACHE, cutoff_request, completed, stopped | broken, None
                )

    def test_delta_cache_accounts_for_replayed_edges_and_trailing_cutoffs(self) -> None:
        request = Request(
            "f" * 40, "d" * 64, "medium", "Repaired", "AuthorizationSafe", 500_000_000
        )
        baseline = row("projected-classes", request) | {
            "states": "4145",
            "generated_named_edges": "18695",
            "work": "71926318",
            "search_work": "71926318",
            "analysis_work": "62725",
            "atom_classes": [["User", ["U2", "U3"]], ["Role", ["Viewer", "Role2", "Role3"]]],
        }
        cache = {
            "hits": "9",
            "replayed_edges": "17",
            "retained_keys": "8",
            "retained_ordinals": "24",
            "retained_delta_words": "277",
        }
        current = baseline | {"mode": CLASS_DELTA, "delta_cache": cache}
        self.assertEqual(
            validate(CLASS_DELTA, request, current),
            validate("projected-classes", request, baseline),
        )
        for changed in (
            {"replayed_edges": "18696"},
            {"replayed_edges": "8"},
            {"retained_delta_words": "262145"},
            {"retained_keys": "0"},
            {"retained_ordinals": "33"},
            {"hits": "0"},
        ):
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                validate(CLASS_DELTA, request, current | {"delta_cache": cache | changed})
        stopped = current | {
            "outcome": "cutoff",
            "cutoff": "traversal",
            "work": "500000000",
            "search_work": "500000000",
            "delta_cache": cache | {"replayed_edges": "8"},
        }
        self.assertEqual(validate(CLASS_DELTA, request, stopped).cutoff, "traversal")
        with self.assertRaises(ValueError):
            validate(
                CLASS_DELTA, request, stopped | {"delta_cache": cache | {"replayed_edges": "7"}}
            )
        with self.assertRaises(ValueError):
            validate("projected-classes", request, baseline | {"delta_cache": cache})
        unique = Request("f" * 40, "d" * 64, "unique-guard", "Measure", "Defined", 500_000_000)
        low_reuse = row(PLAIN_DELTA, unique) | {
            "states": "4096",
            "generated_named_edges": "24576",
            "delta_cache": dict.fromkeys(cache, "0"),
            "work": "50000",
            "search_work": "50000",
        }
        self.assertEqual(validate(PLAIN_DELTA, unique, low_reuse).outcome, "holds")
        with self.assertRaises(ValueError):
            validate(PLAIN_DELTA, unique, low_reuse | {"work": "900", "search_work": "900"})
        with self.assertRaises(ValueError):
            validate(PLAIN_DELTA, unique, low_reuse | {"delta_cache": cache})

    def test_projection_only_cache_controls_require_the_expected_reuse(self) -> None:
        for scope, scenario, prop, graph, hits in [
            ("inbox-safe", "Safe", "AtMostOnce", (27, 72), "20"),
            ("unique-guard", "Measure", "Defined", (4096, 24576), "0"),
        ]:
            request = Request("f" * 40, "d" * 64, scope, scenario, prop, 500_000_000)
            receipt = row(PLAIN_CACHE, request) | {
                "states": str(graph[0]),
                "generated_named_edges": str(graph[1]),
                "search_work": "100000",
                "work": "100000",
                "empty_cache": {
                    "hits": hits,
                    "charged_work": "0" if hits == "0" else "1000",
                    "retained_keys": "1",
                    "retained_ordinals": "1",
                },
            }
            with self.subTest(scope=scope):
                result = validate(PLAIN_CACHE, request, receipt)
                self.assertEqual((result.states, result.edges), graph)
                empty = receipt["empty_cache"]
                assert isinstance(empty, dict)
                inverse = empty | (
                    {"hits": "1", "charged_work": "1000"}
                    if hits == "0"
                    else {"hits": "0", "charged_work": "0"}
                )
                with self.assertRaises(ValueError):
                    validate(PLAIN_CACHE, request, receipt | {"empty_cache": inverse})

    def test_stress_requires_grounding_work_and_cannot_exhaust_projection_alone(self) -> None:
        request = Request(
            "f" * 40, "d" * 64, "stress", "Repaired", "AuthorizationSafe", 7_000_000_000
        )
        report = row("projected-classes", request) | {
            "states": "17729",
            "generated_named_edges": "95414",
            "atom_classes": [
                ["User", ["U2", "U3", "U4", "U5", "U6", "U7"]],
                ["Role", ["Viewer", "Role2", "Role3", "Role4", "Role5"]],
            ],
        }
        boundary = 880 * 17729 + 50
        self.assertEqual(
            validate(
                "projected-classes",
                request,
                report | {"work": str(boundary), "search_work": str(boundary)},
            ).outcome,
            "holds",
        )
        with self.assertRaisesRegex(ValueError, "undercharged grounded bindings"):
            validate(
                "projected-classes",
                request,
                report
                | {
                    "work": str(boundary - 1),
                    "search_work": str(boundary - 1),
                },
            )
        with self.assertRaisesRegex(ValueError, "retention ceiling"):
            validate(
                "projected",
                request,
                row("projected", request)
                | {
                    "states": "1943621",
                    "generated_named_edges": "8324932",
                },
            )

    def test_prefix_requires_labeled_counts_and_binding_work(self) -> None:
        receipt = row("ordinary") | {
            "mode": "prefix",
            "analysis_work": "50",
            "binding_candidates": "200",
            "prefix_rejections": "10",
        }
        report = validate("prefix", REQUEST, receipt)
        self.assertEqual((report.states, report.edges), (93, 144))
        self.assertEqual((report.binding_candidates, report.prefix_rejections), (200, 10))
        for change in (
            {"count_basis": "representative"},
            {"states": "13"},
            {"prefix_rejections": "57"},
            {"binding_candidates": "851"},
        ):
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate("prefix", REQUEST, receipt | change)
        premature = receipt | {"outcome": "cutoff", "cutoff": "admission"}
        with self.assertRaises(ValueError):
            validate("prefix", REQUEST, premature)
        stopped = premature | {
            "states": "0",
            "generated_named_edges": "0",
            "binding_candidates": "0",
            "prefix_rejections": "0",
            "analysis_work": "0",
        }
        self.assertEqual(validate("prefix", REQUEST, stopped).cutoff, "admission")
        with self.assertRaises(ValueError):
            validate("prefix", REQUEST, stopped | {"analysis_work": "1"})
        self.assertEqual(
            validate(
                "prefix", REQUEST, stopped | {"cutoff": "planning", "analysis_work": "1"}
            ).cutoff,
            "planning",
        )
        with self.assertRaises(ValueError):
            validate("prefix", REQUEST, stopped | {"cutoff": "planning", "states": "1"})
        with self.assertRaises(ValueError):
            validate("prefix", REQUEST, stopped | {"cutoff": "retention"})

    def test_combined_receipt_requires_representative_counts_and_prefix_work(self) -> None:
        mode = "projected-prefix"
        receipt = row(mode) | {"binding_candidates": "200", "prefix_rejections": "10"}
        measured = validate(mode, REQUEST, receipt)
        self.assertEqual(
            (measured.states, measured.edges, measured.prefix_rejections), (13, 32, 10)
        )
        for change in (
            {"count_basis": "labeled"},
            {"states": "93"},
            {"binding_candidates": None},
            {"prefix_rejections": "169"},
            {"outcome": "cutoff", "cutoff": "planning"},
        ):
            with self.subTest(change=change), self.assertRaises((TypeError, ValueError)):
                validate(mode, REQUEST, receipt | change)
        cutoff = receipt | {"outcome": "cutoff", "cutoff": "retention"}
        self.assertEqual(validate(mode, REQUEST, cutoff).cutoff, "retention")

    def test_projected_symmetry_binds_swap_and_planning_phase(self) -> None:
        request = Request("f" * 40, "d" * 64, "medium", "Repaired", "AuthorizationSafe", 1000)
        mode = "projected-symmetry"
        receipt = row(mode, request) | {
            "atom_swap": ["User", "U2", "U3"],
            "states": "16381",
            "generated_named_edges": "69215",
        }
        self.assertEqual(validate(mode, request, receipt).states, 16_381)
        for change in ({"atom_swap": ["User", "U1", "U2"]}, {"states": "30187"}):
            with self.assertRaises(ValueError):
                validate(mode, request, receipt | change)
        cutoff = receipt | {"outcome": "cutoff", "cutoff": "planning"}
        with self.assertRaisesRegex(ValueError, "later phase"):
            validate(mode, request, cutoff)
        cutoff |= {"states": "0", "generated_named_edges": "0"}
        with self.assertRaisesRegex(ValueError, "non-planning work"):
            validate(mode, request, cutoff)
        cutoff["analysis_work"] = cutoff["search_work"]
        self.assertEqual(validate(mode, request, cutoff).cutoff, "planning")

    def test_class_receipt_binds_the_medium_orbit_and_planning_phase(self) -> None:
        request = Request("f" * 40, "d" * 64, "medium", "Repaired", "AuthorizationSafe", 1000)
        mode = "projected-classes"
        receipt = row(mode, request) | {
            "atom_classes": [["User", ["U2", "U3"]], ["Role", ["Viewer", "Role2", "Role3"]]],
            "states": "4145",
            "generated_named_edges": "18695",
        }
        self.assertEqual(validate(mode, request, receipt).states, 4_145)
        for change in (
            {"atom_classes": [["User", ["U2", "U3"]]]},
            {"states": "9389", "generated_named_edges": "40675"},
            {"outcome": "cutoff", "cutoff": "planning"},
        ):
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate(mode, request, receipt | change)
        cutoff = receipt | {
            "outcome": "cutoff",
            "cutoff": "planning",
            "states": "0",
            "generated_named_edges": "0",
        }
        with self.assertRaisesRegex(ValueError, "non-planning work"):
            validate(mode, request, cutoff)
        cutoff["analysis_work"] = cutoff["search_work"]
        self.assertEqual(validate(mode, request, cutoff).cutoff, "planning")

    def test_large_class_completions_use_the_large_oracle_and_allowance(self) -> None:
        request = Request(
            "f" * 40, "d" * 64, "large", "Repaired", "AuthorizationSafe", 2_000_000_000
        )
        mode = "projected-classes"
        receipt = row(mode, request) | {
            "atom_classes": [
                ["User", ["U2", "U3", "U4", "U5"]],
                ["Role", ["Viewer", "Role2", "Role3"]],
            ],
            "states": "9265",
            "generated_named_edges": "45312",
            "work": "1000000000",
            "search_work": "1000000000",
        }
        self.assertEqual(validate(mode, request, receipt).edges, 45_312)
        for change in (
            {"atom_classes": [["User", ["U2", "U3"]], ["Role", ["Viewer", "Role2", "Role3"]]]},
            {"generated_named_edges": "45311"},
            {"limit": "500000000"},
        ):
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate(mode, request, receipt | change)

    def test_replay_cutoff_retains_unknown_work_only_for_ordinary_replay(self) -> None:
        receipt = row("ordinary") | {
            "outcome": "cutoff",
            "cutoff": "replay",
            "work": None,
            "replay_work": None,
        }
        self.assertIsNone(validate("ordinary", REQUEST, receipt).work)
        with self.assertRaises(ValueError):
            validate("ordinary", REQUEST, receipt | {"cutoff": "check"})
        with self.assertRaises(ValueError):
            validate("ordinary", REQUEST, receipt | {"witness_depth": 5})

    def test_joint_requires_strict_replay_and_a_five_action_violation(self) -> None:
        request = Request("f" * 40, "d" * 64, "small", "JointPromotion", "NoUnexpectedAdmin", 1000)
        receipt = row("projected", request) | {
            "outcome": "violation",
            "witness_depth": 5,
            "work": "990",
            "replay_work": "90",
        }
        self.assertEqual(validate("projected", request, receipt).depth, 5)
        for change in ({"witness_depth": 4}, {"replay_work": "0", "work": "900"}):
            with self.assertRaises(ValueError):
                validate("projected", request, receipt | change)

    def test_paired_class_baseline_requires_the_ordered_joint_witness(self) -> None:
        request = Request("f" * 40, "d" * 64, "small", "JointPromotion", "NoUnexpectedAdmin", 1000)
        reference = row("projected", request) | {
            "outcome": "violation",
            "witness_depth": 5,
            "replay_work": "10",
            "work": "910",
        }
        expected = ["issue", "accept", "delegate", "review", "promote"]
        self.assertEqual(
            validate(
                "projected",
                request,
                reference | {"witness_actions": expected},
                require_named_replay=True,
            ).depth,
            5,
        )
        for update in (
            {},
            {"witness_actions": ["issue", "accept", "delegate", "delegate", "promote"]},
        ):
            with self.subTest(update=update), self.assertRaisesRegex(ValueError, "action sequence"):
                validate("projected", request, reference | update, require_named_replay=True)

    def test_repeatability_preserves_work_phase_boundaries(self) -> None:
        request = Request("f" * 40, "d" * 64, "small", "JointPromotion", "NoUnexpectedAdmin", 1000)
        receipt = row("projected", request) | {
            "outcome": "violation",
            "witness_depth": 5,
            "work": "990",
            "replay_work": "90",
        }
        baseline = validate("projected", request, receipt)
        for changes in ({"search_work": "901", "replay_work": "89"}, {"analysis_work": "51"}):
            with self.subTest(changes=changes):
                self.assertNotEqual(validate("projected", request, receipt | changes), baseline)
        cutoff = row("ordinary", request) | {
            "outcome": "cutoff",
            "cutoff": "replay",
            "work": None,
            "replay_work": None,
        }
        self.assertNotEqual(
            validate("ordinary", request, cutoff),
            validate("ordinary", request, cutoff | {"search_work": "901"}),
        )

    def test_product_digest_uses_frozen_tree_and_ignores_non_product_files(self) -> None:
        with TemporaryDirectory() as folder:
            root = Path(folder)
            product_files = {
                "Cargo.toml": b"[workspace]\n",
                "Cargo.lock": b"lock\n",
                "rust-toolchain.toml": b"channel\n",
                "crates/lab/Cargo.toml": b"lab\n",
                "crates/lab/src/main.rs": b"fn main() {}\n",
                "examples/control.model": b"model Test {}\n",
            }
            for name, body in (
                product_files.items()
                | {
                    "examples/README.md": b"description",
                    "examples/.cache/excluded.model": b"cached",
                    "crates/lab/tests/ignored.rs": b"test",
                }.items()
            ):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(body)

            def git(*args: str) -> str:
                return subprocess.run(
                    ["git", *args],
                    cwd=root,
                    check=True,
                    capture_output=True,
                    text=True,
                ).stdout.strip()

            git("init")
            git("add", ".")
            git(
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "fixture",
            )
            revision = git("rev-parse", "HEAD")
            expected = hashlib.sha256(b"workbench-product-source-v1\0")
            for name, body in sorted(product_files.items(), key=lambda item: item[0].split("/")):
                expected.update(name.encode() + b"\0" + body + b"\0")
            (root / "crates/lab/src/main.rs").write_text("dirty build input")
            self.assertEqual(frozen_product_source(revision, root), expected.hexdigest())

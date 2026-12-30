# SPDX-License-Identifier: MPL-2.0
"""Verify that strict qualification retains every trial before rejecting a cutoff."""

import json
import sys
from collections.abc import Sequence
from itertools import permutations
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest import TestCase, skipUnless
from unittest.mock import patch

from compare_performance import main, run_projected, sha256
from compare_projection import SCHEMA, Request
from generate import LEVELS, near_small, source_for
from measure_process import Measurement
from measure_reduced_check import run_reduced_check
from repaired_counts import repaired_class_counts, repaired_counts


@skipUnless(sys.platform == "linux", "Linux CPU affinity and resource accounting")
class AuthorizationCompletionTest(TestCase):
    def test_strict_completion_rejects_a_cutoff_even_at_full_counts(self) -> None:
        tiny_states, tiny_edges = repaired_counts(LEVELS["tiny"])
        states, transitions = repaired_counts(LEVELS["medium"])
        tiny = {"outcome": "holds", "states": tiny_states, "transitions": tiny_edges}
        medium = {"outcome": "holds", "states": states, "transitions": transitions}
        cutoff = medium | {"outcome": "work_cutoff"}
        tlc = {"outcome": "holds", "distinct_states": states, "states_generated": transitions + 1}

        with TemporaryDirectory() as temporary:
            directory = Path(temporary)
            java, jar, cli = (directory / name for name in ("java", "tlc.jar", "workbench"))
            for path in (java, jar, cli):
                path.write_bytes(b"fixture")
            output = directory / "evidence"
            argv = [
                "compare_performance.py",
                "--scope",
                "medium",
                "--java",
                str(java),
                "--jar",
                str(jar),
                "--workbench",
                str(cli),
                "--revision",
                "1" * 40,
                "--output",
                str(output),
                "--repeat",
                "2",
                "--require-exhaustion",
            ]
            with (
                patch("compare_performance.sys.argv", argv),
                patch("compare_performance.platform.platform", return_value="linux"),
                patch("compare_performance.os.sched_getaffinity", return_value={0}),
                patch("compare_performance.os.sched_setaffinity"),
                patch("compare_performance.TLC_SHA256", sha256(jar)),
                patch("compare_performance.platform.platform", return_value="fixture Linux"),
                patch(
                    "compare_performance.subprocess.run",
                    return_value=CompletedProcess([str(java), "-version"], 0, stderr="mock Java"),
                ),
                patch("compare_performance.run_workbench", side_effect=[tiny, cutoff, medium]),
                patch("compare_performance.run_tlc", return_value=tlc),
                self.assertRaisesRegex(SystemExit, "1 authorization trials did not exhaust"),
            ):
                main()

            receipt = json.loads((output / "benchmark.json").read_text())
            self.assertTrue(receipt["require_exhaustion"])
            rows = [json.loads(line) for line in (output / "trials.jsonl").read_text().splitlines()]
            self.assertEqual(
                [(row["trial"], row["arm"], row["outcome"]) for row in rows],
                [
                    (0, "tlc", "holds"),
                    (0, "workbench", "work_cutoff"),
                    (1, "workbench", "holds"),
                    (1, "tlc", "holds"),
                ],
            )

    def test_projected_arm_checks_the_grounded_work_at_both_held_out_placements(self) -> None:
        names = ("small-plus-workspaces-fixed-homes", "small-plus-workspaces-spread-homes")
        for name in names:
            with self.subTest(scope=name), TemporaryDirectory() as temporary:
                self.assert_projected_binding_floor(name, Path(temporary))

    def assert_projected_binding_floor(self, name: str, root: Path) -> None:
        revision = "1" * 40
        source, lab = root / "test.model", root / "lab"
        scope = near_small()[name]
        source.write_text(source_for(scope))
        states, edges = repaired_class_counts(scope)
        minimum_work = (
            states * scope.users * (5 * scope.workspaces + scope.channels * (scope.roles + 4))
        )
        request = Request(
            revision, sha256(source), name, "Repaired", "AuthorizationSafe", 1_200_000_000
        )
        receipt = {
            "schema": SCHEMA,
            "revision": revision,
            "source_sha256": request.source_sha256,
            "mode": "projected-classes",
            "scenario": request.scenario,
            "property": request.property,
            "limit": str(request.limit),
            "phase_events": False,
            "count_basis": "representative",
            "atom_classes": [["Role", ["Viewer", "Role2"]]],
            "outcome": "holds",
            "cutoff": None,
            "analysis_work": "100",
            "replay_work": "0",
            "states": str(states),
            "generated_named_edges": str(edges),
        }

        def child(
            command: Sequence[str | Path],
            directory: Path,
            stdout: Path,
            stderr: Path,
            seconds: float,
            rss_kib: int | None,
        ) -> Measurement:
            self.assertEqual(
                tuple(command),
                (
                    lab,
                    "projection",
                    "projected-classes",
                    source,
                    "Repaired",
                    "AuthorizationSafe",
                    str(request.limit),
                    "Role:Viewer,Role2",
                ),
            )
            self.assertEqual((seconds, rss_kib), (20, 768 * 1024))
            self.assertEqual(stdout.parent, directory)
            self.assertEqual(stderr.parent, directory)
            stdout.write_text(json.dumps(receipt))
            return Measurement(0, None, 1, 1, 0, 1024, 1024, 1024)

        with patch("compare_performance.run_process", side_effect=child):
            receipt.update(work=str(100 + minimum_work), search_work=str(100 + minimum_work))
            result = run_projected(lab, request, source, root / "exact", 20, 768 * 1024)
            self.assertEqual((result["states"], result["transitions"]), (states, edges))
            receipt.update(work=str(99 + minimum_work), search_work=str(99 + minimum_work))
            with self.assertRaisesRegex(ValueError, "falls below the grounded binding count"):
                run_projected(lab, request, source, root / "short", 20, 768 * 1024)

    def test_projection_uses_independent_graph_counts_and_all_six_arm_orders(self) -> None:
        tiny_states, tiny_edges = repaired_counts(LEVELS["tiny"])
        states, transitions = repaired_counts(LEVELS["medium"])
        reps, edges = repaired_class_counts(LEVELS["medium"])
        tiny = {"outcome": "holds", "states": tiny_states, "transitions": tiny_edges}
        medium = {"outcome": "holds", "states": states, "transitions": transitions}
        tlc = {"outcome": "holds", "distinct_states": states, "states_generated": transitions + 1}
        revision = "1" * 40
        calls = 0
        trial_problem = ""

        def projected_child(
            command: Sequence[str | Path],
            directory: Path,
            stdout: Path,
            stderr: Path,
            seconds: float,
            rss_kib: int | None,
        ) -> Measurement:
            nonlocal calls
            calls += 1
            source = Path(command[3])
            self.assertEqual(command[1:3], ["projection", "projected-classes"])
            self.assertEqual(
                command[4:],
                [
                    "Repaired",
                    "AuthorizationSafe",
                    "500000000",
                    "User:U2,U3",
                    "Role:Viewer,Role2,Role3",
                ],
            )
            self.assertEqual((seconds, rss_kib), (10, 768 * 1024))
            self.assertEqual(stdout.parent, directory)
            self.assertEqual(stderr.parent, directory)
            crossed_limit = calls == 1
            if trial_problem == "changed binary" and calls == 6:
                Path(command[0]).write_bytes(b"different lab build")
            if not crossed_limit:
                work = "200" if trial_problem == "undercharged" else "1000000"
                if trial_problem == "changed result" and calls == 6:
                    work = "1000001"
                stdout.write_text(
                    json.dumps(
                        {
                            "schema": SCHEMA,
                            "revision": revision,
                            "source_sha256": sha256(source),
                            "mode": "projected-classes",
                            "scenario": "Repaired",
                            "property": "AuthorizationSafe",
                            "limit": "500000000",
                            "phase_events": False,
                            "count_basis": "representative",
                            "atom_classes": [
                                ["User", ["U2", "U3"]],
                                ["Role", ["Viewer", "Role2", "Role3"]],
                            ],
                            "outcome": "holds",
                            "cutoff": None,
                            "work": work,
                            "search_work": work,
                            "analysis_work": "100",
                            "replay_work": "0",
                            "states": str(reps),
                            "generated_named_edges": str(edges),
                        }
                    )
                )
            return Measurement(
                -9 if crossed_limit else 0,
                "wall_cutoff" if crossed_limit else None,
                10 if crossed_limit else 5,
                5,
                0,
                1024,
                1024,
                1024,
            )

        for trial_problem, failure, message in (
            ("", SystemExit, "1 authorization trials did not exhaust"),
            ("changed binary", ValueError, "Benchmark input changed"),
            ("changed result", ValueError, "Projected native result changed"),
            ("undercharged", ValueError, "Projected work falls below"),
        ):
            calls = 0
            with TemporaryDirectory() as temporary:
                directory = Path(temporary)
                java, jar, cli, lab = (
                    directory / name for name in ("java", "tlc.jar", "cli", "lab")
                )
                for path in (java, jar, cli, lab):
                    path.write_bytes(b"fixture")
                output = directory / "evidence"
                argv = [
                    "compare_performance.py",
                    "--scope",
                    "medium",
                    "--java",
                    str(java),
                    "--jar",
                    str(jar),
                    "--workbench",
                    str(cli),
                    "--projection-lab",
                    str(lab),
                    "--revision",
                    revision,
                    "--output",
                    str(output),
                    "--repeat",
                    "6",
                    "--require-exhaustion",
                ]
                with (
                    patch("compare_performance.sys.argv", argv),
                    patch("compare_performance.os.sched_getaffinity", return_value={0}),
                    patch("compare_performance.os.sched_setaffinity"),
                    patch("compare_performance.TLC_SHA256", sha256(jar)),
                    patch("compare_performance.platform.platform", return_value="fixture Linux"),
                    patch(
                        "compare_performance.subprocess.run",
                        return_value=CompletedProcess(
                            [str(java), "-version"],
                            0,
                            stderr="mock Java",
                        ),
                    ),
                    patch("compare_performance.frozen_product_source", return_value="2" * 64),
                    patch(
                        "compare_performance.identity",
                        return_value={"build_revision": revision, "binary_sha256": sha256(lab)},
                    ) as check_identity,
                    patch("compare_performance.run_workbench", side_effect=[tiny, *([medium] * 6)]),
                    patch("compare_performance.run_tlc", return_value=tlc),
                    patch("compare_performance.run_process", side_effect=projected_child),
                    self.assertRaisesRegex(failure, message),
                ):
                    main()
                check_identity.assert_called_once()
                if trial_problem == "undercharged":
                    self.assertEqual(calls, 2)
                    continue
                receipt = json.loads((output / "benchmark.json").read_text())
                self.assertEqual(receipt["projection_lab"]["build_revision"], revision)
                rows = [
                    json.loads(line) for line in (output / "trials.jsonl").read_text().splitlines()
                ]
                orders = list(permutations(("tlc", "workbench", "projected-classes")))
                expected = [arm for order in orders for arm in order]
                if trial_problem == "changed result":
                    expected = expected[:-2]
                self.assertEqual([row["arm"] for row in rows], expected)
                projected = [row for row in rows if row["arm"] == "projected-classes"]
                self.assertEqual(calls, 6)
                self.assertEqual(projected[0]["outcome"], "wall_cutoff")
                self.assertIsNone(projected[0]["states"])
                for row in projected[1:]:
                    self.assertEqual(row["count_basis"], "representative")
                    self.assertEqual((row["states"], row["transitions"]), (reps, edges))

    def test_reduced_cli_checks_identity_completion_and_work(self) -> None:
        with TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, cli = root / "medium.model", root / "model-workbench"
            scope = LEVELS["medium"]
            source.write_text(source_for(scope))
            request = Request(
                "1" * 40, sha256(source), "medium", "Repaired", "AuthorizationSafe", 500_000_000
            )
            states, edges = repaired_class_counts(scope)
            work = (
                states * scope.users * (5 * scope.workspaces + scope.channels * (scope.roles + 4))
                + 100
            )

            receipt = {
                "schema": "model-workbench/reduced-safety-check/v1",
                "engine": {"revision": request.revision},
                "source_sha256": request.source_sha256,
                "request": {
                    "scenario": "Repaired",
                    "property": "AuthorizationSafe",
                    "work_limit": str(request.limit),
                    "trace_requested": False,
                    "classes": [
                        {"sort": "User", "members": ["U2", "U3"]},
                        {"sort": "Role", "members": ["Viewer", "Role2", "Role3"]},
                    ],
                },
                "check": {
                    "status": "checked",
                    "result": {
                        "verdict": {"kind": "holds"},
                        "expectation": "holds",
                        "judgement": "met",
                        "representatives": str(states),
                        "generated_named_edges": str(edges),
                        "work": {"used": str(work), "analysis": "100", "replay": "0"},
                    },
                },
                "trace": None,
            }

            def child(
                command: Sequence[str | Path],
                directory: Path,
                stdout: Path,
                stderr: Path,
                seconds: float,
                rss_kib: int | None,
            ) -> Measurement:
                self.assertEqual(
                    tuple(command),
                    (
                        cli,
                        "check",
                        source,
                        "--scenario",
                        "Repaired",
                        "--property",
                        "AuthorizationSafe",
                        "--work-limit",
                        str(request.limit),
                        "--reduce-safety",
                        "--binding-strategy",
                        "enumerate",
                        "--json",
                        "--symmetry-class",
                        "User=U2,U3",
                        "--symmetry-class",
                        "Role=Viewer,Role2,Role3",
                    ),
                )
                self.assertEqual((seconds, rss_kib), (10, 768 * 1024))
                self.assertEqual((stdout.parent, stderr.parent), (directory, directory))
                stdout.write_text(json.dumps(receipt))
                return Measurement(0, None, 1, 1, 0, 1024, 1024, 1024)

            with patch("measure_reduced_check.run_process", side_effect=child):
                result = run_reduced_check(cli, request, source, root / "valid", 10, 768 * 1024)
                self.assertEqual((result["states"], result["transitions"]), (states, edges))
                receipt["check"]["result"]["work"]["used"] = str(work - 1)
                with self.assertRaisesRegex(ValueError, "falls below the grounded binding count"):
                    run_reduced_check(cli, request, source, root / "short", 10, 768 * 1024)
                receipt["source_sha256"] = "a" * 64
                with self.assertRaisesRegex(ValueError, "identity does not match"):
                    run_reduced_check(cli, request, source, root / "foreign", 10, 768 * 1024)

    def test_reduced_cli_campaign_requires_lab_agreement_and_balances_arm_order(self) -> None:
        for fault in ("none", "drift", "cutoff"):
            with self.subTest(fault=fault), TemporaryDirectory() as temporary:
                root = Path(temporary)
                cli, lab, output = root / "cli", root / "lab", root / "results"
                for executable in (cli, lab):
                    executable.write_text(executable.name)
                revision = "1" * 40
                argv = [
                    "compare_performance.py",
                    "--workbench",
                    str(cli),
                    "--projection-lab",
                    str(lab),
                    "--revision",
                    revision,
                    "--output",
                    str(output),
                    "--scope",
                    "medium",
                    "--repeat",
                    "30",
                    "--reduced-check",
                    "--require-projected-completion",
                    "--rss-mib",
                    "256",
                ]
                tiny_states, tiny_edges = repaired_counts(LEVELS["tiny"])
                medium_states, medium_edges = repaired_counts(LEVELS["medium"])
                ordinary = {
                    "outcome": "holds",
                    "states": medium_states,
                    "transitions": medium_edges,
                }
                initial = ordinary | {"states": tiny_states, "transitions": tiny_edges}
                reps, edges = repaired_class_counts(LEVELS["medium"])
                certified = {
                    "outcome": "holds",
                    "states": reps,
                    "transitions": edges,
                    "work": 12_000_000,
                    "analysis_work": 100,
                    "cutoff": None,
                    "limit": None,
                    "count_basis": "representative",
                }
                result = certified | {"work": certified["work"] + int(fault == "drift")}
                if fault == "cutoff":
                    result = {
                        "outcome": "wall_cutoff",
                        "limit": "wall_cutoff",
                        "states": None,
                        "transitions": None,
                    }
                with (
                    patch("compare_performance.sys.argv", argv),
                    patch("compare_performance.os.sched_getaffinity", return_value={0}),
                    patch("compare_performance.os.sched_setaffinity"),
                    patch("compare_performance.frozen_product_source", return_value="2" * 64),
                    patch(
                        "compare_performance.identity", return_value={"binary_sha256": sha256(lab)}
                    ),
                    patch(
                        "compare_performance.run_workbench",
                        side_effect=[
                            initial,
                            {"outcome": "work_cutoff", "states": 10, "transitions": 12},
                            *([ordinary] * 29),
                        ],
                    ),
                    patch("compare_performance.run_tlc") as tlc,
                    patch("compare_performance.run_projected", return_value=certified),
                    patch(
                        "compare_performance.run_reduced_check",
                        side_effect=[result, *([certified] * 29)],
                    ),
                ):
                    if fault == "drift":
                        with self.assertRaisesRegex(ValueError, "native result changed"):
                            main()
                        continue
                    if fault == "cutoff":
                        with self.assertRaisesRegex(SystemExit, "1 reduced trials did not exhaust"):
                            main()
                    else:
                        main()
                tlc.assert_not_called()
                report = json.loads((output / "benchmark.json").read_text())
                self.assertTrue(report["reduced_check"])
                self.assertNotIn("java", report)
                rows = [
                    json.loads(line) for line in (output / "trials.jsonl").read_text().splitlines()
                ]
                orders = list(permutations(("reduced-check", "workbench", "projected-classes")))
                self.assertEqual(
                    [row["arm"] for row in rows], [arm for order in orders * 5 for arm in order]
                )

    def test_labeled_control_alternates_the_two_cli_builds(self) -> None:
        with TemporaryDirectory() as temporary:
            root = Path(temporary)
            standard, baseline, output = root / "standard", root / "baseline", root / "results"
            for executable in (standard, baseline):
                executable.write_text(executable.name)
            argv = [
                "compare_performance.py",
                "--workbench",
                str(standard),
                "--labeled-baseline",
                str(baseline),
                "--output",
                str(output),
                "--revision",
                "1" * 40,
                "--scope",
                "small",
                "--repeat",
                "2",
                "--require-exhaustion",
            ]

            def completed(scope: str) -> dict[str, int | str]:
                states, edges = repaired_counts(LEVELS[scope])
                return {"outcome": "holds", "states": states, "transitions": edges}

            with (
                patch("compare_performance.sys.argv", argv),
                patch("compare_performance.platform.platform", return_value="linux"),
                patch("compare_performance.os.sched_getaffinity", return_value={0}),
                patch("compare_performance.os.sched_setaffinity"),
                patch(
                    "compare_performance.subprocess.run",
                    side_effect=[
                        CompletedProcess([], 0, stdout=b"check --reduce-safety"),
                        CompletedProcess([], 0, stdout=b"check"),
                    ],
                ),
                patch(
                    "compare_performance.run_workbench",
                    side_effect=[completed("tiny"), *([completed("small")] * 4)],
                ) as workbench,
                patch("compare_performance.run_tlc") as tlc,
            ):
                main()

            tlc.assert_not_called()
            self.assertEqual(
                [call.args[0] for call in workbench.call_args_list],
                [standard, baseline, standard, standard, baseline],
            )
            metadata = json.loads((output / "benchmark.json").read_text())
            self.assertEqual(metadata["workbench_sha256"], sha256(standard))
            self.assertEqual(metadata["labeled_baseline_sha256"], sha256(baseline))
            self.assertIn("--reduce-safety", (output / "workbench-help.txt").read_text())
            self.assertNotIn("--reduce-safety", (output / "labeled-baseline-help.txt").read_text())

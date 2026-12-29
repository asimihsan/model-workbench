#!/usr/bin/env python3
"""Focused profile evidence/parser contracts. Fixtures are synthetic controls."""

import gzip
import html
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from argparse import Namespace
from contextlib import suppress
from pathlib import Path
from unittest.mock import call, patch

sys.dont_write_bytecode = True

from cargo_binary import binary_path, build_artifact
from profile_analyze import (
    ProfileManifest,
    analyze,
    digest,
    summarize_perf_periods,
    tree_digest,
    verify_identity,
    verify_recorded_inputs,
)
from profile_capture import capture, retain_target_status, target_duration, validate_jemalloc
from profile_instruments import collapse as collapse_instruments
from profile_resolve_addresses import rewrite_folded, trace_images
from profile_sample import collapse


class ProfileTests(unittest.TestCase):
    def test_sample_duration_retains_buffer_at_upper_bound(self) -> None:
        self.assertEqual(target_duration(295, "sample"), 300)
        self.assertEqual(target_duration(300, "xctrace"), 300)
        for value in range(296, 301):
            with self.assertRaisesRegex(ValueError, "1..295"):
                target_duration(value, "sample")

    def test_build_artifact_selects_the_requested_executable(self) -> None:
        def artifact(name: str) -> str:
            return json.dumps(
                {
                    "reason": "compiler-artifact",
                    "target": {"name": name},
                    "executable": f"/tmp/target/{name}",
                }
            )

        events = [artifact("model-workbench-lab"), artifact("model-workbench")]
        self.assertEqual(build_artifact(events).name, "model-workbench-lab")
        self.assertEqual(build_artifact(events, "model-workbench").name, "model-workbench")
        with self.assertRaises(ValueError):
            build_artifact(events[:1], "model-workbench")

    def test_build_artifact_and_effective_target_directory(self) -> None:
        artifact = json.dumps(
            {
                "reason": "compiler-artifact",
                "target": {"name": "model-workbench-lab"},
                "executable": "/tmp/custom output/model-workbench-lab",
            }
        )
        self.assertEqual(
            build_artifact([artifact]), Path("/tmp/custom output/model-workbench-lab").resolve()
        )
        with self.assertRaises(ValueError):
            build_artifact([])
        with tempfile.TemporaryDirectory(prefix="cargo metadata space ") as directory:
            root = Path(directory)
            (root / "src").mkdir()
            (root / "src/main.rs").write_text("fn main() {}\n")
            (root / "Cargo.toml").write_text(
                '[package]\nname="model-workbench-lab"\nversion="0.1.0"\nedition="2024"\n'
            )
            subprocess.run(
                ["cargo", "generate-lockfile", "--offline"],
                cwd=root,
                check=True,
                capture_output=True,
            )
            (root / ".cargo").mkdir()
            destination = root / "config output space"
            (root / ".cargo/config.toml").write_text(
                "[build]\ntarget-dir = " + json.dumps(str(destination)) + "\n"
            )
            clean = {key: value for key, value in os.environ.items() if key != "CARGO_TARGET_DIR"}
            with patch.dict(os.environ, clean, clear=True):
                self.assertEqual(
                    binary_path("profiling", root), destination / "profiling/model-workbench-lab"
                )
            override = root / "environment output space"
            with patch.dict(os.environ, {"CARGO_TARGET_DIR": str(override)}):
                self.assertEqual(
                    binary_path("release", root), override / "release/model-workbench-lab"
                )
                built = subprocess.run(
                    [
                        "cargo",
                        "build",
                        "--offline",
                        "--locked",
                        "--message-format=json-render-diagnostics",
                    ],
                    cwd=root,
                    capture_output=True,
                    text=True,
                    check=True,
                )
                actual = build_artifact(built.stdout.splitlines())
                self.assertEqual(actual, (override / "debug/model-workbench-lab").resolve())
                subprocess.run([str(actual)], check=True)

    def test_xml_escaped_image_path_reaches_resolver_decoded(self) -> None:
        with tempfile.TemporaryDirectory(prefix="xml & path ") as directory:
            binary = Path(directory) / 'binary "quoted"'
            binary.write_bytes(b"controlled-image")
            text = (
                '<table><binary path="'
                + html.escape(str(binary), quote=True)
                + '" load-addr="0x1000" arch="arm64" UUID="ABC"/></table>'
            )
            (image,) = trace_images(text)
            self.assertEqual(image.path, str(binary))
            self.assertEqual(Path(image.path).read_bytes(), b"controlled-image")

            def probe(path: str) -> str:
                self.assertEqual(Path(path).read_bytes(), b"controlled-image")
                return "abc"

            def resolve(image: object, addresses: list[str]) -> list[str]:
                self.assertEqual(addresses, ["0x1010"])
                return ["resolved_control"]

            rewritten, unresolved = rewrite_folded("root;0x1010 17", [image], resolve, probe)
            self.assertEqual((rewritten, unresolved), ("root;resolved_control 17", 0))

    def test_timeout_and_interrupt_reap_owned_processes(self) -> None:
        scripts = Path(__file__).resolve().parent
        # Intermediate exits immediately: its stopped child is reparented and
        # detached from the profiler's process group before cancellation.
        intermediate = "import os,signal,subprocess,sys; from pathlib import Path; p=subprocess.Popen([sys.argv[1],'30'],start_new_session=True); os.kill(p.pid,signal.SIGSTOP); Path(sys.argv[2]).write_text(str(p.pid))"
        fixture = "import subprocess,sys,time; from pathlib import Path; subprocess.run([sys.executable,'-c',sys.argv[1],sys.argv[2],sys.argv[3]],check=True); Path(sys.argv[4]).write_text('ready'); time.sleep(30)"
        harness = "import sys; from pathlib import Path; sys.path.insert(0,sys.argv[1]); from profile_capture import command\ntry:\n result=command([sys.executable,'-c',sys.argv[2],*sys.argv[3:7]],Path(sys.argv[7]),'control',timeout=float(sys.argv[8]),owned_binary=Path(sys.argv[4]))\nexcept KeyboardInterrupt:\n result=130\nprint(result)"
        for interrupted in (False, True):
            with (
                self.subTest(interrupted=interrupted),
                tempfile.TemporaryDirectory(prefix="owned profiler ") as directory,
            ):
                out = Path(directory)
                binary = out / "profiled-binary"
                shutil.copyfile("/bin/sleep", binary)
                binary.chmod(0o755)
                orphan_pid, ready = out / "orphan.pid", out / "ready"
                unrelated = subprocess.Popen(["/bin/sleep", "30"], start_new_session=True)
                controller = subprocess.Popen(
                    [
                        sys.executable,
                        "-c",
                        harness,
                        str(scripts),
                        fixture,
                        intermediate,
                        str(binary),
                        str(orphan_pid),
                        str(ready),
                        str(out),
                        "30" if interrupted else "0.75",
                    ],
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                    start_new_session=True,
                )
                try:
                    deadline = time.monotonic() + 5
                    while (
                        not ready.exists()
                        and controller.poll() is None
                        and time.monotonic() < deadline
                    ):
                        time.sleep(0.02)
                    self.assertTrue(ready.exists())
                    if interrupted:
                        controller.send_signal(signal.SIGINT)
                    stdout, stderr = controller.communicate(timeout=10)
                    self.assertEqual(controller.returncode, 0, stderr)
                    self.assertEqual(stdout.strip(), "130" if interrupted else "124", stderr)
                    self.assertIsNone(unrelated.poll(), "cleanup touched unrelated process")
                    pids = [int(orphan_pid.read_text()), int((out / "control.pid").read_text())]
                    for pid in pids:
                        state = subprocess.run(
                            ["ps", "-p", str(pid), "-o", "stat="],
                            capture_output=True,
                            text=True,
                            check=False,
                        ).stdout.strip()
                        self.assertTrue(
                            not state or state.startswith("Z"),
                            f"owned PID {pid} still live: {state}",
                        )
                finally:
                    if controller.poll() is None:
                        controller.kill()
                    controller.communicate(timeout=5)
                    unrelated.kill()
                    unrelated.wait(timeout=5)
                    if orphan_pid.exists():
                        with suppress(ProcessLookupError):
                            os.kill(int(orphan_pid.read_text()), signal.SIGKILL)

    def test_cpu_profiler_cycles_and_typed_references(self) -> None:
        # Structure follows the real CPU Profiler XML; control weights are synthetic.
        xml = """<trace-query-result><row><cycle-weight id="1">23</cycle-weight><tagged-backtrace id="2"><frame id="3" name="leaf"/><frame id="4" name="root"/></tagged-backtrace></row><row><cycle-weight ref="1"/><tagged-backtrace ref="2"/></row></trace-query-result>"""
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "cpu-profile.xml"
            path.write_text(xml)
            stacks, rows = collapse_instruments(path)
            self.assertEqual(dict(stacks), {"root;leaf": 46})
            self.assertEqual(rows, 2)

    def test_sample_tree_conserves_counts_and_extracts_self_weight(self) -> None:
        # Same branch-prefix grammar as actual macOS 27 sample output.
        text = """Call graph:
    10 Thread_123   DispatchQueue_1: com.apple.main-thread (serial)
      10 start  (in dyld) + 1 [0x123]
      + 10 main  (in profiled-binary) + 1 [0x124]
      +   7 model_workbench_eval  (in profiled-binary) + 1 [0x125]
      +   ! 3 clone  (in profiled-binary) + 1 [0x126]
      +   ! 2 leaf  (in profiled-binary) + 1 [0x127]
      +   3 other  (in profiled-binary) + 1 [0x128]
Total number in stack (recursive counted multiple):
"""
        folded = collapse(text)
        self.assertEqual(sum(folded.values()), 10)
        self.assertEqual(folded["thread;start;main;model_workbench_eval"], 2)
        self.assertEqual(folded["thread;start;main;other"], 3)

    def test_sample_rejects_missing_or_inconsistent_tree(self) -> None:
        with self.assertRaises(ValueError):
            collapse("no samples")
        with self.assertRaises(ValueError):
            collapse("Call graph:\n    1 root\n      2 child\n")

    def test_failed_capture_keeps_a_partial_receipt(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory) / "capture"
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(__file__).with_name("profile_capture.py")),
                    "mem",
                    "lock6-relational",
                    "--binary",
                    str(Path(directory) / "missing"),
                    "--out",
                    str(out),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode, 2)
            manifest = json.loads((out / "manifest.json").read_text())
            self.assertEqual((manifest["status"], manifest["completeness"]), ("failed", "partial"))
            self.assertIsNone(manifest["target_exit"])
            self.assertFalse((out / "dhat-heap.json").exists())

    def test_target_success_survives_profiler_failure_without_upgrading_capture(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            (out / "target.status").write_text("0\n")
            manifest = {
                "status": "failed",
                "completeness": "partial",
                "target_exit": None,
                "profiler_exit": 124,
            }
            retain_target_status(out, manifest)
            self.assertEqual(manifest["target_exit"], 0)
            self.assertEqual((manifest["status"], manifest["completeness"]), ("failed", "partial"))
            (out / "target.status").write_text("not-an-exit-code")
            manifest["target_exit"] = None
            retain_target_status(out, manifest)
            self.assertIsNone(manifest["target_exit"])
            self.assertIn("target_status_error", manifest)

    def test_empty_or_unattributed_jemalloc_cannot_pass(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            (out / "heap").mkdir()
            profile = out / "heap/checkpoint.pb.gz"
            summary = out / "heap/checkpoint.json"
            profile.write_bytes(gzip.compress(b"synthetic-unattributed-test-payload"))
            summary.write_text(json.dumps({"stack_samples": 0}))
            with self.assertRaisesRegex(ValueError, "no allocation stack"):
                validate_jemalloc(out)
            summary.write_text(json.dumps({"stack_samples": 1}))
            with self.assertRaisesRegex(ValueError, "no Workbench symbol"):
                validate_jemalloc(out)

    def test_linux_perf_records_explicit_event_even_on_failure(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            original = out / "lab"
            original.write_bytes(b"test binary")
            args = Namespace(
                kind="cpu",
                workload="lock6-relational",
                binary=original,
                identity_from=None,
                work_limit=None,
                execution=None,
                duration=5,
                cpu_backend="xctrace",
                perf_event="cycles:u",
            )
            manifest: ProfileManifest = {}
            with (
                patch("profile_capture.platform.system", return_value="Linux"),
                patch("profile_capture.subprocess.run") as identity,
                patch("profile_capture.tool_version", return_value="fixture"),
                patch("profile_capture.command", return_value=255) as recorder,
            ):
                identity.return_value.stdout = "{}"
                with self.assertRaisesRegex(RuntimeError, "profiler failed with status 255"):
                    capture(args, out, manifest)
                self.assertEqual(
                    recorder.call_args.args[0][:10],
                    [
                        "perf",
                        "record",
                        "--per-thread",
                        "--user-callchains",
                        "-e",
                        "cycles:u",
                        "-F",
                        "99",
                        "--call-graph",
                        "fp",
                    ],
                )
            self.assertEqual(manifest["perf_event"], "cycles:u")
            self.assertEqual(manifest["cpu_backend"], "perf")
            self.assertEqual(manifest["profiler_exit"], 255)

    def test_linux_perf_reports_event_units_and_preserves_legacy(self) -> None:
        variants = (
            ("cpu-clock:u", "cpu_clock_event_period"),
            ("task-clock:u", "task_clock_event_period"),
            ("cycles:u", "cycles"),
        )
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            binary = out / "profiled-binary"
            binary.write_bytes(b"test binary")
            (out / "stacks.folded").write_text("model_workbench::sample 2\n")
            manifest = {"platform": "Linux", "binary_sha256": digest(binary)}
            command = ["perf", "script", "-i", str(out / "perf.data")]
            periods = out / "perf-periods.txt"

            for event, unit in variants:
                with self.subTest(event=event), patch("profile_analyze.execute") as execute:
                    periods.write_text(f"     1 {event}:\n   7000000001 {event}:\n\n")
                    result = analyze(out, manifest | {"perf_event": event})
                    self.assertEqual(result["sample_weight"], "perf_samples")
                    self.assertEqual(result["total_weight"], 2)
                    self.assertEqual(
                        result["perf_periods"],
                        {"event": event, "sample_count": 2, "period_sum": 7000000002, "unit": unit},
                    )
                    self.assertEqual(
                        execute.call_args_list[:2],
                        [
                            call([*command, "-F", "period,event", "-G"], output=periods),
                            call([*command, "-F", "-period"], output=out / "perf-script.txt"),
                        ],
                    )

            with patch("profile_analyze.execute") as execute:
                legacy = analyze(out, manifest)
                self.assertEqual(legacy["sample_weight"], "cpu_clock_event_period")
                self.assertNotIn("perf_periods", legacy)
                self.assertEqual(
                    execute.call_args_list[0], call(command, output=out / "perf-script.txt")
                )

            with self.assertRaisesRegex(ValueError, "unknown recorded Linux perf event"):
                analyze(out, manifest | {"perf_event": "instructions:u"})

            with (
                patch("profile_analyze.execute"),
                self.assertRaisesRegex(ValueError, "do not account for"),
            ):
                periods.write_text("7 cycles:u:\n")
                analyze(out, manifest | {"perf_event": "cycles:u"})

    def test_linux_perf_period_rows_reject_incomplete_or_mixed_data(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "periods.txt"
            cases = ("\n", "0 cycles:u:\n", "cycles:u:\n")
            for invalid in cases:
                with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                    path.write_text(invalid)
                    summarize_perf_periods(path, "cycles:u")

            path.write_text("1 cycles:u:\n10 cpu_core/cycles/u:\n")
            with self.assertRaisesRegex(ValueError, "unexpected Linux perf event.*cpu_core"):
                summarize_perf_periods(path, "cycles:u")

    def test_changed_raw_samples_cannot_be_reanalyzed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            raw = out / "perf.data"
            raw.write_bytes(b"original raw samples")
            manifest = {"platform": "Linux", "artifacts": {"perf.data": {"sha256": digest(raw)}}}
            verify_recorded_inputs(out, manifest)
            raw.write_bytes(b"changed raw samples")
            with self.assertRaises(ValueError):
                verify_recorded_inputs(out, manifest)

    def test_failed_reanalysis_invalidates_complete_status(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            binary = out / "profiled-binary"
            binary.write_bytes(b"old binary")
            manifest = {
                "kind": "cpu",
                "platform": "Linux",
                "binary_sha256": digest(binary),
                "status": "passed",
                "completeness": "complete",
            }
            (out / "manifest.json").write_text(json.dumps(manifest))
            binary.write_bytes(b"changed binary")
            result = subprocess.run(
                [sys.executable, str(Path(__file__).with_name("profile_analyze.py")), str(out)],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode, 2)
            updated = json.loads((out / "manifest.json").read_text())
            self.assertEqual((updated["status"], updated["completeness"]), ("failed", "partial"))
            self.assertIn("changed", updated["last_analysis_error"])

    def test_changed_binary_or_symbols_cannot_reanalyze(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            binary = out / "profiled-binary"
            binary.write_bytes(b"old binary")
            manifest = {"platform": "Linux", "binary_sha256": digest(binary)}
            verify_identity(out, manifest)
            binary.write_bytes(b"new binary")
            with self.assertRaises(ValueError):
                verify_identity(out, manifest)
            symbols = out / "symbols"
            symbols.mkdir()
            (symbols / "dwarf").write_bytes(b"old symbols")
            old = tree_digest(symbols)
            (symbols / "dwarf").write_bytes(b"new symbols")
            self.assertNotEqual(tree_digest(symbols), old)


if __name__ == "__main__":
    unittest.main()

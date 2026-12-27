#!/usr/bin/env python3
"""Synthetic controls for Linux gperftools capture and x86-64 ELF resolution."""

import json
import struct
import sys
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import patch

sys.dont_write_bytecode = True

from profile_analyze import ProfileManifest, analyze, digest, verify_recorded_inputs
from profile_capture import capture
from profile_gperftools import CPU_PROFILE, capture_environment, read_profile, resolve

HEADER = struct.pack("<5Q", 0, 3, 0, 10000, 0)
TRAILER = struct.pack("<3Q", 0, 1, 0)
ELF = b"\x7fELF\x02\x01" + b"\0" * 12 + b"\x3e\0"
MAPPED_PATH = "/original capture/profiled-binary"
MAPS = f"71000000-71001000 r-xp 00002000 08:03 123 {MAPPED_PATH}\n".encode()
PROGRAM_HEADERS = "  LOAD 0x002000 0x0000000000403000 0x403000 0x50 0x50 R E 0x1000\n"
SYMBOLS = "0x403002\nmodel_workbench::leaf\n??:0\n0x40300f\nmodel_workbench::caller\n??:0\n"


def sample(count: int, *pcs: int) -> bytes:
    return struct.pack(f"<{2 + len(pcs)}Q", count, len(pcs), *pcs)


class GperftoolsTests(unittest.TestCase):
    def test_standalone_capture_clears_only_profiler_and_output_naming_overrides(self) -> None:
        naming_sources = (
            {"SLURM_JOB_ID": "17", "SLURM_PROCID": "0"},
            {"SLURM_JOB_ID": "17"},
            {"PMIX_RANK": "0"},
            {"OMPI_HOME": "/usr/lib/mpi"},
            {"PMI_RANK": "0"},
            {"CPUPROFILE_USE_PID": "1"},
        )
        unrelated = {"PMI_SIZE": "8", "SLURM_CPUS_PER_TASK": "2", "CPUPROFILE_CUSTOM": "keep"}
        for settings in naming_sources:
            with self.subTest(settings=settings):
                environment = unrelated | settings
                env = capture_environment(
                    environment, Path("/lib/libprofiler.so"), Path("/capture")
                )
                self.assertEqual(env["CPUPROFILE"], "/capture/gperftools.prof")
                for name in settings.keys() - {"SLURM_PROCID"}:
                    self.assertNotIn(name, env)
                self.assertEqual(env.get("SLURM_PROCID"), settings.get("SLURM_PROCID"))
                self.assertEqual({key: env[key] for key in unrelated}, unrelated)
                self.assertEqual(environment, unrelated | settings)

    def test_parser_rejects_partial_zero_and_malformed_samples(self) -> None:
        count = sample(1, 0x71000002)
        for raw in (b"", HEADER + count, HEADER + TRAILER, HEADER + sample(1, 0) + TRAILER):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                read_profile(raw)
        period, stacks, maps = read_profile(HEADER + count + count + TRAILER + MAPS)
        self.assertEqual(period, 10000)
        self.assertEqual(stacks, {(0x71000002,): 2})
        self.assertIn(MAPPED_PATH, maps)

    def test_exact_retained_elf_maps_resolve_with_offsets_and_return_addresses(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            binary = out / "profiled-binary"
            binary.write_bytes(ELF)
            profile = out / CPU_PROFILE
            profile.write_bytes(
                HEADER + sample(9, 0x71000002, 3, 0x71000010) + sample(2, 100) + TRAILER + MAPS
            )
            with patch(
                "profile_gperftools.subprocess.check_output",
                side_effect=[PROGRAM_HEADERS, SYMBOLS],
            ) as tool:
                stacks, period = resolve(binary, MAPPED_PATH, 4096, profile)
            self.assertEqual(period, 10000)
            self.assertEqual(
                stacks,
                {"model_workbench::caller;[external];model_workbench::leaf": 9, "[external]": 2},
            )
            self.assertEqual(tool.call_args.kwargs["input"], "0x403002\n0x40300f\n")
            with (
                patch("profile_gperftools.subprocess.check_output", return_value=PROGRAM_HEADERS),
                self.assertRaisesRegex(ValueError, "no mapping"),
            ):
                resolve(binary, "/wrong/profiled-binary", 4096, profile)

    def test_backend_owns_timer_environment_and_analysis_inputs(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            out = root / "capture"
            out.mkdir()
            binary, library = root / "lab", root / "libprofiler.so"
            binary.write_bytes(ELF)
            library.write_bytes(ELF)
            args = Namespace(
                kind="cpu",
                workload="lock6-relational",
                binary=binary,
                identity_from=None,
                work_limit=None,
                execution=None,
                duration=3,
                cpu_backend="gperftools",
                gperftools_lib=library,
            )
            manifest: ProfileManifest = {"platform": "Linux"}
            with (
                patch("profile_capture.platform.system", return_value="Linux"),
                patch("profile_capture.platform.machine", return_value="x86_64"),
                patch("profile_capture.subprocess.run") as identity,
                patch("profile_capture.command", return_value=255) as recorder,
                patch.dict("os.environ", {"CPUPROFILE_REALTIME": "", "CPUPROFILESIGNAL": "9"}),
                self.assertRaisesRegex(RuntimeError, "profiler failed with status 255"),
            ):
                identity.return_value.stdout = "{}"
                capture(args, out, manifest)
            command, _, _, env = recorder.call_args.args
            self.assertEqual(command[0], str(out / "profiled-binary"))
            self.assertEqual(env["CPUPROFILE"], str(out / CPU_PROFILE))
            self.assertEqual(env["CPUPROFILE_FREQUENCY"], "100")
            self.assertEqual(env["LD_PRELOAD"], str(library))
            self.assertNotIn("CPUPROFILE_REALTIME", env)
            self.assertNotIn("CPUPROFILESIGNAL", env)
            self.assertEqual(manifest["gperftools"]["library_sha256"], digest(library))
            raw = out / CPU_PROFILE
            raw.write_bytes(HEADER + sample(9, 0x71000002) + TRAILER + MAPS)
            manifest["artifacts"] = {CPU_PROFILE: {"sha256": digest(raw)}}
            verify_recorded_inputs(out, manifest)
            folded = out / "stacks.folded"
            folded.write_text("model_workbench::leaf 9\n")
            with (
                patch("profile_analyze.execute") as execute,
                patch(
                    "profile_gperftools.subprocess.check_output",
                    side_effect=[PROGRAM_HEADERS, SYMBOLS.split("0x40300f")[0]],
                ),
            ):
                manifest["gperftools"].update(mapped_binary=MAPPED_PATH, page_size=4096)
                result = analyze(out, manifest)
            self.assertEqual(execute.call_args_list[0].args[0], ["rustfilt"])
            self.assertEqual(result["sample_weight"], "process_cpu_timer_samples")
            self.assertEqual(result["gperftools_period_us"], 10000)
            self.assertEqual(result["workbench_stack_weight"], 9)
            raw.write_bytes(json.dumps(result).encode())
            with self.assertRaisesRegex(ValueError, "profiler input changed"):
                verify_recorded_inputs(out, manifest)


if __name__ == "__main__":
    unittest.main()

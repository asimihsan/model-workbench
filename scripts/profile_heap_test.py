"""Boundary and native-import contracts for offline jemalloc conversion."""

from __future__ import annotations

import gzip
import math
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from perfetto.trace_processor import TraceProcessor
from profile_heap_convert import (
    Mapping,
    convert_checkpoints,
    encode,
    parse_dump,
    target_addresses,
)

RAW = """heap_v2/131072
t*: 1: 4096 [0: 0]
@ 0x2011 0x2021
  t*: 1: 4096 [0: 0]
MAPPED_LIBRARIES:
00002000-00003000 r-xp 00001000 00:01 1 /captured/path with spaces
"""


class HeapContracts(unittest.TestCase):
    def test_sampling_units_and_return_addresses_match_upstream_correction(self) -> None:
        rate, samples, mappings = parse_dump(RAW)
        self.assertEqual(rate, 131072)
        self.assertEqual(samples, [([0x2010, 0x2020], int(4096 / -math.expm1(-4096 / rate)))])
        self.assertEqual(
            mappings, [Mapping(0x2000, 0x3000, 0x1000, "/captured/path with spaces", "r-xp")]
        )

    def test_incomplete_dumps_cannot_masquerade_as_empty_heap(self) -> None:
        for raw in (
            "",
            "heap_v2/0\n",
            "heap_v2/131072\n@ 0x100\n",
            RAW.split("MAPPED_LIBRARIES")[0],
        ):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                parse_dump(raw)

    def test_elf_segment_virtual_address_and_captured_mapping_drive_resolution(self) -> None:
        mapping = Mapping(0x8000, 0x9000, 0x1000, "/target")
        headers = "LOAD 0x001000 0x004000 0x004000 0x001000 0x001000 R E 0x1000\n"
        with patch("profile_heap_convert.subprocess.check_output", return_value=headers):
            self.assertEqual(
                target_addresses(Path("unused"), [mapping], "/target", [0x8010]), {0x8010: 0x4010}
            )
            self.assertEqual(target_addresses(Path("unused"), [mapping], "/wrong", [0x8010]), {})

    def test_wrong_binary_fails_before_resolution(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            capture = Path(directory)
            (capture / "profiled-binary").write_bytes(b"changed binary")
            with self.assertRaisesRegex(ValueError, "identity mismatch"):
                convert_checkpoints(capture, "0" * 64)

    def test_lld_load_segments_share_file_page_but_not_virtual_page(self) -> None:
        # Real LLD layout reproduced during independent review. Three segments
        # start in file page zero; only the PC's byte lies in the RX segment.
        headers = """LOAD 0x000000 0x000000 0x000000 0x0002dc 0x0002dc R 0x1000
LOAD 0x0002e0 0x0012e0 0x0012e0 0x000040 0x000040 R E 0x1000
LOAD 0x000320 0x002320 0x002320 0x000090 0x000ce0 RW 0x1000
"""
        mapping = Mapping(0x55001000, 0x55002000, 0, "/target", "r-xp")
        with patch("profile_heap_convert.subprocess.check_output", return_value=headers):
            self.assertEqual(
                target_addresses(Path("unused"), [mapping], "/target", [0x550012E0]),
                {0x550012E0: 0x12E0},
            )

    def test_executable_alias_permissions_and_image_bias_are_checked(self) -> None:
        headers = """LOAD 0x000000 0x000000 0x000000 0x001000 0x001000 R 0x1000
LOAD 0x000000 0x002000 0x002000 0x001000 0x001000 R E 0x1000
LOAD 0x001000 0x003000 0x003000 0x001000 0x001000 R E 0x1000
"""
        mappings = [
            Mapping(0x55002000, 0x55003000, 0, "/target", "r-xp"),
            Mapping(0x55003000, 0x55004000, 0x1000, "/target", "r-xp"),
        ]
        with patch("profile_heap_convert.subprocess.check_output", return_value=headers):
            self.assertEqual(
                target_addresses(Path("unused"), mappings, "/target", [0x55002010, 0x55003010]),
                {0x55002010: 0x2010, 0x55003010: 0x3010},
            )
            bad = [mappings[0], Mapping(0x66003000, 0x66004000, 0x1000, "/target", "r-xp")]
            with self.assertRaisesRegex(ValueError, "unique ELF LOAD"):
                target_addresses(Path("unused"), bad, "/target", [0x55002010, 0x66003010])

    def test_native_perfetto_import_conserves_weights_and_named_frames(self) -> None:
        _, samples, mappings = parse_dump(RAW)
        encoded = encode(
            samples, mappings, {0x2010: "model_workbench::owned"}, "test", mappings[0].path
        )
        self.assertIn(b"model_workbench::owned", gzip.decompress(encoded))
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory) / "heap.pb.gz"
            profile.write_bytes(encoded)
            with TraceProcessor(trace=str(profile)) as processor:
                totals = list(
                    processor.query("SELECT sum(value) AS bytes FROM __intrinsic_aggregate_sample")
                )
                names = list(
                    processor.query("SELECT name FROM stack_profile_frame WHERE name IS NOT NULL")
                )
        self.assertEqual(totals[0].bytes, samples[0][1])
        self.assertIn("model_workbench::owned", [row.name for row in names])

    def test_native_perfetto_import_retains_empty_sample_type(self) -> None:
        _, _, mappings = parse_dump(RAW)
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory) / "empty.pb.gz"
            profile.write_bytes(encode([], mappings, {}, "test", mappings[0].path))
            with TraceProcessor(trace=str(profile)) as processor:
                rows = list(
                    processor.query(
                        "SELECT sample_type_type, sample_type_unit FROM __intrinsic_aggregate_profile"
                    )
                )
        self.assertEqual(
            [(row.sample_type_type, row.sample_type_unit) for row in rows],
            [("inuse_space", "bytes")],
        )


if __name__ == "__main__":
    unittest.main()

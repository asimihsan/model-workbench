"""Profile transformation boundaries; real Perfetto acceptance uses retained captures."""

import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

from perfetto_analyze import analyze, resolve_xml


class PerfettoTests(unittest.TestCase):
    def test_symbol_pass_preserves_measurements_and_typed_references(self) -> None:
        xml = """<?xml version="1.0"?>
<trace-query-result><node><schema name="cpu-profile"/>
<row><sample-time id="1">123456</sample-time><cycle-weight id="2">999</cycle-weight>
<tagged-backtrace id="3"><frame id="4" name="model_workbench::a&amp;b" addr="0x123"/></tagged-backtrace></row>
<row><sample-time>123457</sample-time><cycle-weight ref="2"/><tagged-backtrace ref="3"/></row>
</node></trace-query-result>"""
        with tempfile.TemporaryDirectory() as directory:
            source, destination = Path(directory) / "source.xml", Path(directory) / "resolved.xml"
            source.write_text(xml)
            self.assertEqual(resolve_xml(source, destination), (2, 0))
            output = destination.read_text()
            self.assertTrue(output.startswith('<?xml version="1.0"?>\n<trace-query-result>'))
            expected = ET.fromstring(xml)
            actual = ET.fromstring(output)
            for tag in ["sample-time", "cycle-weight", "tagged-backtrace"]:
                before = [(item.attrib, item.text) for item in expected.iter(tag)]
                after = [(item.attrib, item.text) for item in actual.iter(tag)]
                self.assertEqual(before, after)
            self.assertEqual(next(actual.iter("frame")).get("name"), "model_workbench::a&b")

    def test_non_cpu_export_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "source.xml"
            source.write_text(
                '<trace-query-result><schema name="time-profile"/></trace-query-result>'
            )
            with self.assertRaisesRegex(ValueError, "cpu-profile"):
                resolve_xml(source, Path(directory) / "resolved.xml")

    def test_failed_capture_cannot_become_accepted_analysis(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            capture = Path(directory)
            (capture / "manifest.json").write_text('{"status":"failed","completeness":"partial"}')
            with self.assertRaisesRegex(ValueError, "complete successful"):
                analyze(capture, capture / "perfetto")


if __name__ == "__main__":
    unittest.main()

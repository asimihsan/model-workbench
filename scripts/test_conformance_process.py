"""Check process evidence and timeout boundaries with controlled adapters."""

import os
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, skipUnless

DRIVER = Path(__file__).with_name("run_conformance_process.py")


@skipUnless(os.name == "posix", "process group supervision needs POSIX")
class ConformanceProcessTests(TestCase):
    def run_adapter(self, source: str, deadline: str) -> subprocess.CompletedProcess[str]:
        with TemporaryDirectory() as directory:
            path = Path(directory) / "adapter.py"
            path.write_text(source)
            return subprocess.run(
                [sys.executable, "-B", DRIVER, deadline, path],
                capture_output=True,
                check=False,
                text=True,
                timeout=10,
            )

    def test_reports_actual_adapter_output_and_exit(self) -> None:
        result = self.run_adapter('print("captured")\nraise SystemExit(3)\n', "5")
        self.assertEqual((result.returncode, result.stdout), (3, "captured\n"))
        self.assertEqual(result.stderr, "")

    def test_kills_descendants_and_reports_an_unresolved_deadline(self) -> None:
        result = self.run_adapter(
            "import os, time\n"
            "if os.fork() == 0:\n"
            "    time.sleep(12)\n"
            "else:\n"
            '    print("started", flush=True)\n'
            "    time.sleep(12)\n",
            "1",
        )
        self.assertEqual((result.returncode, result.stdout), (3, "started\n"))
        self.assertIn("stopped before it completed", result.stderr)

    def test_invalid_deadline_does_not_run_the_adapter(self) -> None:
        result = self.run_adapter('print("unexpected execution")\n', "0")
        self.assertEqual((result.returncode, result.stdout), (2, ""))

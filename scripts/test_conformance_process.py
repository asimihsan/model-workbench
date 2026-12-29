"""Check process evidence and timeout boundaries with controlled adapters."""

import os
import subprocess
import sys
from contextlib import suppress
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from unittest import TestCase, skipUnless

DRIVER = Path(__file__).with_name("run_conformance_process.py")


@skipUnless(os.name == "posix", "process group supervision needs POSIX")
class ConformanceProcessTests(TestCase):
    def run_adapter(
        self,
        source: str,
        deadline: str,
        *,
        capture: bool = False,
        payload: str = "",
    ) -> subprocess.CompletedProcess[str]:
        with TemporaryDirectory() as directory:
            path = Path(directory) / "adapter.py"
            path.write_text(source)
            return subprocess.run(
                [
                    sys.executable,
                    "-B",
                    DRIVER,
                    deadline,
                    *(("--capture-stdout",) if capture else ()),
                    path,
                ],
                input=payload,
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

    def test_records_piped_input_only_after_a_completed_capture(self) -> None:
        script = "import sys\nprint(sys.stdin.read(), end='')\n"
        for size in (16, 256 * 1024):
            payload = "x" * size
            with self.subTest(size=size):
                result = self.run_adapter(script, "5", capture=True, payload=payload)
                self.assertEqual(
                    (result.returncode, result.stdout, result.stderr), (0, payload, "")
                )

    def test_capture_cutoffs_withhold_partial_output_and_do_not_wait_for_a_descendant(self) -> None:
        overflow = self.run_adapter(
            'import sys\nsys.stdout.write("x" * (256 * 1024 + 1))\n',
            "5",
            capture=True,
        )
        self.assertEqual((overflow.returncode, overflow.stdout), (3, ""))
        self.assertIn("exceeded the capture byte limit", overflow.stderr)

        leaked_pipe = self.run_adapter(
            "import os, time\n"
            "if os.fork() == 0:\n"
            "    time.sleep(12)\n"
            "else:\n"
            "    print('partial', flush=True)\n",
            "1",
            capture=True,
        )
        self.assertEqual((leaked_pipe.returncode, leaked_pipe.stdout), (3, ""))
        self.assertIn("stopped before it completed", leaked_pipe.stderr)

    def test_capture_does_not_forward_an_unsuccessful_recording(self) -> None:
        result = self.run_adapter(
            'print("incomplete recording")\nraise SystemExit(3)\n',
            "5",
            capture=True,
        )
        self.assertEqual((result.returncode, result.stdout), (3, ""))

    def test_capture_cleans_up_a_descendant_that_closed_stdout(self) -> None:
        result = self.run_adapter(
            "import os, time\n"
            "if os.fork() == 0:\n"
            "    os.close(1)\n"
            "    time.sleep(12)\n"
            "else:\n"
            "    print('complete')\n",
            "5",
            capture=True,
        )
        self.assertEqual((result.returncode, result.stdout, result.stderr), (0, "complete\n", ""))

    def test_capture_closes_its_stdin_copy_for_sequential_callers(self) -> None:
        with TemporaryDirectory() as directory:
            path = Path(directory) / "adapter.py"
            path.write_text("import os, sys\nos.close(0)\nsys.stdout.write('x' * (256 * 1024))\n")
            with subprocess.Popen(
                [sys.executable, "-B", DRIVER, "5", "--capture-stdout", path],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            ) as process:
                inlet = process.stdin
                assert inlet is not None

                def send() -> None:
                    with suppress(BrokenPipeError), inlet:
                        inlet.write(b"y" * (512 * 1024))

                writer = Thread(target=send)
                writer.start()
                writer.join(timeout=3)
                if writer.is_alive():
                    process.kill()
                    writer.join(timeout=3)
                    self.fail("the supervisor retained the request pipe")
                process.stdin = None
                stdout, stderr = process.communicate(timeout=5)
                self.assertEqual((process.returncode, len(stdout), stderr), (0, 256 * 1024, b""))

    def test_interrupt_during_launch_still_reaps_the_new_process_group(self) -> None:
        driver = str(DRIVER.resolve())
        probe = f"""
import os, runpy, signal, subprocess
from unittest.mock import patch
run = runpy.run_path({driver!r})["run"]
popen = subprocess.Popen
launched = []
def spawn(*args, **kwargs):
    child = popen(*args, **kwargs)
    launched.append(child)
    os.kill(os.getpid(), signal.SIGTERM)
    return child

try:
    with patch("subprocess.Popen", side_effect=spawn):
        assert run(__file__, ["child"], 5) == 3
    assert len(launched) == 1
    assert launched[0].returncode == -signal.SIGKILL
finally:
    for child in launched:
        if child.poll() is None:
            child.kill()
            child.wait(timeout=2)
"""
        source = (
            "import sys, time\n"
            "if sys.argv[1:] == ['child']:\n"
            "    time.sleep(12)\n"
            "    sys.exit(0)\n" + probe
        )
        result = self.run_adapter(source, "5")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("stopped before it completed", result.stderr)

"""Exercise the local checks profile with the ordinary Forgejo task inventory."""

import os
import re
import shlex
import subprocess
import tempfile
import unittest
from pathlib import Path
from typing import Any

import yaml
from forgejo.artifact_budget import condition

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ROOT / ".forgejo/workflows/ci.yml"
PROFILE = ROOT / "mise-tasks/ci/checks"


def ordinary_checks() -> list[list[str]]:
    workflow: dict[str, Any] = yaml.load(
        WORKFLOW.read_text(encoding="utf-8"), Loader=yaml.BaseLoader
    )
    selected = []
    possible: dict[str, bool] = {}
    for step in workflow["jobs"]["verify"]["steps"]:
        active = condition(step.get("if"), "refs/heads/main", "checks", possible) is not False
        if "id" in step:
            possible[step["id"]] = active
        if not active:
            continue
        for command in re.findall(r"\bmise run ([^\n]+)", step.get("run", "")):
            arguments = shlex.split(command.partition(" || ")[0])
            if arguments[0] == "ci:artifact-budget":
                # The workflow counts upload slots for its actual Forgejo ref.
                continue
            selected.append(arguments)
    return selected


def comparable_arguments(arguments: list[str]) -> list[str]:
    # The runner and workstation use different evidence roots and SHA variables.
    # Preserve positional arity, model options and literal fixture counts.
    return ["<context>" if value.startswith("$") else value for value in arguments]


class CiChecksTests(unittest.TestCase):
    checkout: Path
    environment: dict[str, str]
    base: str
    revision: str

    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.checkout = Path(directory.name)
        self.git("init", "--quiet")
        (self.checkout / "Cargo.lock").touch()
        self.git("add", "Cargo.lock")
        self.git("commit", "--quiet", "-m", "Base")
        self.base = self.git("rev-parse", "HEAD")
        self.git("update-ref", "refs/remotes/origin/main", self.base)
        self.git("commit", "--quiet", "--allow-empty", "-m", "Candidate")
        self.revision = self.git("rev-parse", "HEAD")
        fake_mise = self.checkout / "mise"
        (self.checkout / ".git/info/exclude").write_text("/mise\n", encoding="utf-8")
        fake_mise.write_text(
            """#!/usr/bin/env bash
set -eu
[[ $1 == run ]]
shift
printf '%s\\t' "$@" >> commands
printf '\\n' >> commands
case $1 in
  check:examples|check:cli-help)
    [[ "$MODEL_WORKBENCH_REVISION" == "$(git rev-parse HEAD)" ]]
    ;;
  check:browser)
    [[ $WORKBENCH_BROWSER_BATCH_PARITY == 0 ]]
    printf '%s\\n' "$WORKBENCH_BROWSER_RECORDING_FIXTURE" \\
      "$WORKBENCH_BROWSER_OPERATION_FIXTURE" > browser-fixtures
    ;;
  oracle:tlc)
    [[ $WORKBENCH_AUTHORIZATION_BENCHMARK == false ]]
    [[ ! -v WORKBENCH_BEN_OR_EVIDENCE ]]
    ;;
esac
if [[ $1 == "${FAIL_TASK:-}" ]]; then
  exit 37
fi
""",
            encoding="utf-8",
        )
        fake_mise.chmod(0o755)
        self.environment = {
            **os.environ,
            "MISE_PROJECT_ROOT": str(self.checkout),
            "PATH": f"{self.checkout}{os.pathsep}{os.environ['PATH']}",
            "WORKBENCH_AUTHORIZATION_BENCHMARK": "true",
            "WORKBENCH_BEN_OR_EVIDENCE": "unexpected",
            "WORKBENCH_BROWSER_BATCH_PARITY": "1",
        }

    def git(self, *args: str) -> str:
        return subprocess.check_output(
            ("git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", *args),
            cwd=self.checkout,
            text=True,
        ).strip()

    def run_profile(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            ("bash", str(PROFILE), *args),
            env=self.environment,
            check=False,
            capture_output=True,
            text=True,
        )

    def commands(self) -> list[list[str]]:
        return [
            line.rstrip("\t").split("\t")
            for line in (self.checkout / "commands").read_text(encoding="utf-8").splitlines()
        ]

    def test_ordinary_inventory_and_evidence_wiring(self) -> None:
        result = self.run_profile()
        self.assertEqual(result.returncode, 0, result.stderr)
        commands = self.commands()
        context = {self.base, self.revision}
        evidence_root = next((self.checkout / "target").glob("ci-checks.*"))
        expanded = [
            [
                "<context>" if value in context or value.startswith(f"{evidence_root}/") else value
                for value in arguments
            ]
            for arguments in commands
        ]
        expected = [comparable_arguments(arguments) for arguments in ordinary_checks()]
        # Local recovery additionally saves to the fresh evidence directory.
        expected[expected.index(["conformance:recovery", "--", "<context>"])].append("<context>")
        self.assertEqual(expanded, expected)
        self.assertIn(["check:prose", "--", "--baseline-ref", self.base], commands)
        self.assertIn(["check:examples", "--", str(evidence_root / "report-contracts")], commands)
        self.assertIn(
            ["conformance:inbox", "--", self.revision, str(evidence_root / "inbox")], commands
        )
        fixtures = (self.checkout / "browser-fixtures").read_text(encoding="utf-8").splitlines()
        self.assertEqual(
            fixtures,
            [
                str(evidence_root / "inbox/inbox-recording-exports"),
                str(evidence_root / "inbox/inbox-operation-recordings"),
            ],
        )
        self.assertIn(["oracle:apalache", "--", str(evidence_root / "write-skew")], commands)

    def test_explicit_baseline_and_cutoff_at_failed_check(self) -> None:
        self.environment["FAIL_TASK"] = "solver:induction-differential"
        result = self.run_profile("HEAD")
        self.assertEqual(result.returncode, 37, result.stderr)
        commands = self.commands()
        self.assertIn(["check:prose", "--", "--baseline-ref", self.revision], commands)
        self.assertEqual(commands[-1], ["solver:induction-differential"])
        self.assertFalse((self.checkout / "browser-fixtures").exists())

    def test_unknown_baseline_stops_before_checks(self) -> None:
        result = self.run_profile("absent")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.checkout / "commands").exists())

    def test_dirty_checkout_stops_before_evidence(self) -> None:
        (self.checkout / "Cargo.lock").write_text("changed", encoding="utf-8")
        result = self.run_profile()
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("clean checkout", result.stderr)
        self.assertFalse((self.checkout / "commands").exists())
        self.assertFalse((self.checkout / "target").exists())

    def test_untracked_files_stop_before_evidence(self) -> None:
        (self.checkout / "untracked.md").touch()
        result = self.run_profile()
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("clean checkout", result.stderr)
        self.assertFalse((self.checkout / "commands").exists())
        self.assertFalse((self.checkout / "target").exists())

import json
import os
import subprocess
import sys
import tempfile
import unittest
from collections.abc import Mapping
from pathlib import Path

from callgrind_reader import Rejected, profile_counts
from collect_profile import (
    SCHEMA,
    heap_counts,
    load_spec,
    sha,
    time_counts,
    verify,
    workload,
)
from profile_records import ReceiptIdentity

SPEC = load_spec()

BINARY = Path("/private/profile/p05_typed_round_trip")
HEAP = {
    "dhatFileVersion": 2,
    "mode": "heap",
    "cmd": str(BINARY),
    "pid": 31,
    "pps": [{"tb": 50, "tbk": 3, "gb": 40, "gbk": 2, "fs": [0]}],
    "ftbl": ["/private/path"],
    "tg": 10,
    "te": 19,
}


class ProfileTest(unittest.TestCase):
    def test_failed_profile_launch_retains_one_exact_receipt(self) -> None:
        root = Path(__file__).resolve().parents[1]
        revision = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=root, text=True
        ).strip()
        with tempfile.TemporaryDirectory() as scratch:
            directory = Path(scratch)
            mise = directory / "mise"
            mise.write_text(
                "#!/usr/bin/env bash\n"
                'if [[ "$STUB_LAUNCH" == yes ]]; then\n'
                "  shift 3\n"
                "  P05_PREPARATION_STATUS=failure exec bash "
                '"$MISE_PROJECT_ROOT/mise-tasks/profile/ci-capture" "$@"\n'
                "fi\n"
                "exit 23\n",
                encoding="utf-8",
            )
            mise.chmod(0o700)
            for profile, preparation, launch, expected in (
                ("rollback", "failure", "no", 1),
                ("visited-state", "success", "no", 23),
                ("fairness-comparison", "success", "yes", 1),
            ):
                with self.subTest(profile=profile):
                    output = directory / "outputs"
                    output.write_text("", encoding="ascii")
                    evidence = directory / profile
                    run = subprocess.run(
                        ["bash", "profile-ci/run.sh", profile],
                        cwd=root,
                        env=os.environ
                        | {
                            "CI": "true",
                            "PATH": f"{directory}:/usr/bin:/bin",
                            "MISE_PROJECT_ROOT": str(root),
                            "GITHUB_SHA": revision,
                            "GITHUB_OUTPUT": str(output),
                            "GITHUB_RUN_ID": "888",
                            "GITHUB_RUN_ATTEMPT": "2",
                            "WORKBENCH_CI_REPOSITORY_ID": SPEC.repository_id,
                            "WORKBENCH_PROFILE_OUTPUT_ROOT": str(evidence),
                            "P05_PREPARATION_STATUS": preparation,
                            "STUB_LAUNCH": launch,
                        },
                        capture_output=True,
                        text=True,
                        check=False,
                        timeout=15,
                    )
                    self.assertEqual(run.returncode, expected, run.stderr)
                    (receipt,) = evidence.rglob("receipt.json")
                    self.assertEqual(
                        output.read_text(encoding="utf-8"), f"receipt_path={receipt.parent}/\n"
                    )
                    body = receipt.read_bytes()
                    self.assertEqual(
                        receipt.with_name("SHA256SUMS").read_text(encoding="ascii"),
                        f"{sha(body)}  receipt.json\n",
                    )
                    value = json.loads(body)
                    self.assertEqual(value["failure"], "profile-preparation")
                    self.assertEqual(
                        value["identity"],
                        {
                            "repository_id": SPEC.repository_id,
                            "source_sha": revision,
                            "workflow_sha": revision,
                            "run_id": "888",
                            "attempt": "2",
                        },
                    )

    def test_named_workload_specs_remain_distinct(self) -> None:
        visited = load_spec("visited-state")
        self.assertEqual(visited.binary_name, "profile_visited_states")
        self.assertEqual(visited.required_label, "visited-state-checks")
        self.assertNotEqual(workload(visited), workload(SPEC))
        fairness = load_spec("fairness-comparison")
        self.assertEqual(fairness.binary_name, "profile_fairness_comparison")
        self.assertEqual(fairness.required_label, "fairness-batch")
        for other in (SPEC, visited):
            for field in workload(fairness):
                self.assertNotEqual(workload(fairness)[field], workload(other)[field])
        with self.assertRaises(Rejected):
            load_spec("../workload")

    def test_heap_scope_and_aggregation(self) -> None:
        self.assertEqual(
            heap_counts(json.dumps(HEAP).encode(), BINARY, 31),
            {
                "allocated_bytes": 50,
                "allocation_count": 3,
                "peak_live_bytes": 40,
                "live_allocations_at_peak": 2,
            },
        )
        for mutation in ({"pid": 32}, {"mode": "copy"}, {"pps": []}, {"ftbl": []}):
            with self.subTest(mutation=mutation), self.assertRaises(Rejected):
                heap_counts(json.dumps(HEAP | mutation).encode(), BINARY, 31)

    def test_heap_command_includes_the_exact_profile_arguments(self) -> None:
        command = f"{BINARY} --count 2"
        report = json.dumps(HEAP | {"cmd": command}).encode()
        self.assertEqual(heap_counts(report, command, 31)["allocation_count"], 3)
        with self.assertRaisesRegex(Rejected, "^dhat-identity$"):
            heap_counts(report, BINARY, 31)
        with self.assertRaisesRegex(Rejected, "^dhat-identity$"):
            heap_counts(b"[]", BINARY, 31)

    def test_call_edges_do_not_contaminate_own_body_count(self) -> None:
        data = f"""# callgrind format
version: 1
pid: 31
cmd: {BINARY}
part: 1
positions: line
events: Ir
summary: 21

ob={BINARY}
fn=p05_typed_round_trip::round_trip
1 18
cfn=unknown
calls=1 1
1 55
ob=/private/path/lib
fn=p05_typed_round_trip::round_trip
1 3

totals: 21
""".encode()
        self.assertEqual(
            profile_counts(data, BINARY, (), 31),
            (21, {"p05_typed_round_trip::round_trip": 18}),
        )
        with self.assertRaises(Rejected):
            profile_counts(data.replace(b"totals: 21", b"totals: 18"), BINARY, (), 31)

    def test_native_units_and_nan_rejection(self) -> None:
        sample = time_counts(b"0.01\t0.02\t0.03\t1536\n")
        self.assertEqual(
            sample,
            {
                "user_cpu_s": 0.01,
                "system_cpu_s": 0.02,
                "elapsed_s": 0.03,
                "peak_rss_kib": 1536,
            },
        )
        with self.assertRaises(Rejected):
            time_counts(b"nan\t0.02\t0.03\t1536\n")

    def test_failed_preparation_preserves_the_attempt_receipt(self) -> None:
        source = "a" * 40
        workflow = "b" * 40
        collector = Path(__file__).with_name("collect_profile.py")
        with tempfile.TemporaryDirectory() as scratch:
            output = Path(scratch) / "attempt"
            result = subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(collector),
                    "--repo-id",
                    SPEC.repository_id,
                    "--source",
                    source,
                    "--workflow",
                    workflow,
                    "--run",
                    "3",
                    "--attempt",
                    "2",
                    "--out",
                    str(output),
                    "--failure",
                    "profile-preparation",
                ],
                check=False,
            )
            self.assertEqual(result.returncode, 1)
            body = (output / "receipt.json").read_bytes()
            receipt = json.loads(body)
            self.assertEqual(receipt["status"], "failed")
            self.assertEqual(receipt["failure"], "profile-preparation")
            self.assertEqual(receipt["identity"]["run_id"], "3")
            self.assertEqual(receipt["identity"]["attempt"], "2")
            self.assertEqual(receipt["identity"]["source_sha"], source)
            self.assertEqual(receipt["identity"]["workflow_sha"], workflow)
            self.assertEqual((output / "SHA256SUMS").read_text(), f"{sha(body)}  receipt.json\n")

    def test_receipt_rejects_wrong_identity_unreviewed_fields_and_corruption(self) -> None:
        identity: ReceiptIdentity = {
            "repository_id": SPEC.repository_id,
            "source_sha": "a" * 40,
            "workflow_sha": "b" * 40,
            "run_id": "3",
            "attempt": "1",
        }
        digest = "f" * 64
        instructions = {
            "source": "valgrind-3.22.0-callgrind",
            "event": "Ir",
            "total_self_instructions": 30,
            "executable_self_instructions": 20,
            "function_self_instructions": {SPEC.required_label: 10},
        }
        receipt = {
            "schema": SCHEMA,
            "status": "complete",
            "identity": identity,
            "build": {
                "compiler": "rustc 1.101.0",
                "target": "aarch64-unknown-linux-gnu",
                "profile": "release",
            },
            "workload": workload(SPEC),
            "binary": {"sha256": digest, "elf_build_id": "abcd0123"},
            "native": {
                "source": "gnu-time",
                "samples": [
                    {
                        "user_cpu_s": 0.1,
                        "system_cpu_s": 0.02,
                        "elapsed_s": 0.2,
                        "peak_rss_kib": 4096,
                    }
                ]
                * 3,
            },
            "instructions": instructions,
            "heap": {
                "source": "valgrind-3.22.0-dhat-heap-v2",
                "boundary": "whole-process",
                "allocated_bytes": 50,
                "allocation_count": 3,
                "peak_live_bytes": 25,
                "live_allocations_at_peak": 2,
            },
        }
        with tempfile.TemporaryDirectory() as path:
            folder = Path(path)

            def store(value: Mapping[str, object]) -> None:
                body = json.dumps(value).encode()
                (folder / "receipt.json").write_bytes(body)
                (folder / "SHA256SUMS").write_text(f"{sha(body)}  receipt.json\n")

            store(receipt)
            self.assertEqual(verify(folder, identity, digest, SPEC), receipt)
            changed_attempt: ReceiptIdentity = {**identity, "attempt": "2"}
            changed_revision: ReceiptIdentity = {**identity, "source_sha": "c" * 40}
            for changed in (changed_attempt, changed_revision):
                with self.subTest(identity=changed), self.assertRaises(Rejected):
                    verify(folder, changed, digest, SPEC)
            tainted = receipt | {
                "instructions": instructions
                | {
                    "function_self_instructions": {SPEC.required_label: 10, "/private/frame": 1},
                },
            }
            store(tainted)
            with self.assertRaises(Rejected):
                verify(folder, identity, digest, SPEC)
            store(receipt)
            (folder / "receipt.json").write_bytes(b"{}\n")
            with self.assertRaises(Rejected):
                verify(folder, identity, digest, SPEC)


if __name__ == "__main__":
    unittest.main()

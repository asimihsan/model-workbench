"""Export and replay the public proof fixtures for release evidence."""

import argparse
import hashlib
import json
import re
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Literal

FIXTURES = Path(__file__).resolve().parents[2] / "examples" / "structural-proof"


@dataclass(frozen=True)
class ProofCase:
    name: str
    phase: Literal["facts", "target"]
    expected_exit: int
    evidence_basis: str


def json_object(value: object) -> dict[str, object]:
    if not isinstance(value, dict):
        raise TypeError("Expected an evidence object")
    fields: dict[str, object] = {}
    for key, item in value.items():
        if not isinstance(key, str):
            raise TypeError("Evidence field names must be strings")
        fields[key] = item
    return fields


def run_json(
    cli: Path, root: Path, destination: Path, expected_exit: int, *args: str
) -> dict[str, object]:
    output = subprocess.run(
        [cli, *args, "--json-v1" if args[0] == "check" else "--json"],
        cwd=root,
        capture_output=True,
        timeout=60,
        check=False,
    )
    if output.returncode != expected_exit:
        raise SystemExit(
            f"{args[0]} returned {output.returncode}, expected {expected_exit}: "
            f"{output.stderr.decode(errors='replace')}"
        )
    destination.write_bytes(output.stdout)
    return json_object(json.loads(output.stdout))


def qualify(cli: Path, root: Path, case: ProofCase) -> None:
    name, phase = case.name, case.phase
    source = f"{name}.model"
    proof = f"{name}.proof.json"
    shutil.copyfile(FIXTURES / source, root / source)
    selection = ("--scenario", "S", "--property", "Valid")
    checked = run_json(
        cli,
        root,
        root / f"{name}.check.json",
        case.expected_exit,
        "check",
        source,
        *selection,
        "--solver",
        "owned",
        "--proof-out",
        proof,
    )
    replay = run_json(
        cli,
        root,
        root / f"{name}.replay.json",
        0,
        "replay-proof",
        source,
        proof,
        *selection,
        "--phase",
        phase,
    )
    proof_digest = hashlib.sha256((root / proof).read_bytes()).hexdigest()
    source_digest = hashlib.sha256((root / source).read_bytes()).hexdigest()
    verify_evidence(case, checked, replay, proof_digest, source_digest)
    print(f"Verified {phase} phase for {source}: {proof_digest}")


def verify_evidence(
    case: ProofCase,
    checked: dict[str, object],
    replay: dict[str, object],
    proof_digest: str,
    source_digest: str,
) -> None:
    name, phase = case.name, case.phase
    payload = json_object(checked["proof"])
    checker = json_object(payload["checker"])
    work = checker["used"]
    if (
        checked["evidence_basis"] != case.evidence_basis
        or payload["status"] != "saved"
        or payload["phase"] != phase
        or replay["status"] != "verified"
        or replay["phase"] != phase
        or not isinstance(work, str)
        or re.fullmatch(r"0|[1-9][0-9]{0,19}", work) is None
        or int(work) >= 2**64
        or replay["work"] != work
        or payload["sha256"] != proof_digest
        or replay["proof_sha256"] != proof_digest
        or checked["source_sha256"] != source_digest
        or replay["source_sha256"] != source_digest
    ):
        raise SystemExit(f"{name}: evidence failed phase, identity, or work verification")
    if phase == "target":
        instance = json_object(checked["instance"])
        bindings = instance["bindings"]
        if checked["outcome"] != "holds" or not isinstance(bindings, list) or len(bindings) != 1:
            raise SystemExit(f"{name}: expected a hold with a legal typed configuration")
        binding = json_object(bindings[0])
        value = json_object(binding["value"])
        if (
            not isinstance(instance.get("scope"), dict)
            or binding["name"] != "grants"
            or value["kind"] != "set"
            or not isinstance(value.get("value"), list)
        ):
            raise SystemExit(f"{name}: expected a hold with a legal typed configuration")
    elif checked["outcome"] != "no_admissible_configuration" or checked["instance"] is not None:
        raise SystemExit(f"{name}: expected inconsistent facts without a configuration")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    options = parser.parse_args()
    cli = options.cli.resolve(strict=True)
    options.output.mkdir()
    qualify(
        cli,
        options.output,
        ProofCase("publishing", "target", 0, "checked_target_proof_and_typed_facts_witness"),
    )
    qualify(cli, options.output, ProofCase("inconsistent", "facts", 2, "checked_facts_proof"))


if __name__ == "__main__":
    main()

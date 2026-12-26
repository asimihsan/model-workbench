"""Export and replay the public proof fixtures for release evidence."""

import argparse
import hashlib
import json
import shutil
import subprocess
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "examples" / "structural-proof"


def run_json(cli, root, destination, expected_exit, *args):
    output = subprocess.run(
        [cli, *args, "--json"],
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
    return json.loads(output.stdout)


def qualify(cli, root, name, phase, expected_exit, evidence_basis):
    source = f"{name}.model"
    proof = f"{name}.proof.json"
    shutil.copyfile(FIXTURES / source, root / source)
    selection = ("--scenario", "S", "--property", "Valid")
    checked = run_json(
        cli,
        root,
        root / f"{name}.check.json",
        expected_exit,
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
    payload = checked["proof"]
    proof_digest = hashlib.sha256((root / proof).read_bytes()).hexdigest()
    source_digest = hashlib.sha256((root / source).read_bytes()).hexdigest()
    if (
        checked["evidence_basis"] != evidence_basis
        or payload["status"] != "saved"
        or payload["phase"] != phase
        or replay["status"] != "verified"
        or replay["phase"] != phase
        or replay["work"] != payload["checker"]["used"]
        or payload["sha256"] != proof_digest
        or replay["proof_sha256"] != proof_digest
        or checked["source_sha256"] != source_digest
        or replay["source_sha256"] != source_digest
    ):
        raise SystemExit(f"{name}: evidence failed phase, identity, or work verification")
    if phase == "target":
        bindings = checked["instance"]["bindings"]
        if (
            checked["outcome"] != "holds"
            or len(bindings) != 1
            or bindings[0]["name"] != "grants"
            or bindings[0]["value"]["kind"] != "set"
        ):
            raise SystemExit(f"{name}: expected a hold with a legal typed configuration")
    elif checked["outcome"] != "no_admissible_configuration" or checked["instance"] is not None:
        raise SystemExit(f"{name}: expected inconsistent facts without a configuration")
    print(f"Verified {phase} phase for {source}: {proof_digest}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    options = parser.parse_args()
    cli = options.cli.resolve(strict=True)
    options.output.mkdir()
    qualify(
        cli,
        options.output,
        "publishing",
        "target",
        0,
        "checked_target_proof_and_typed_facts_witness",
    )
    qualify(cli, options.output, "inconsistent", "facts", 2, "checked_facts_proof")


if __name__ == "__main__":
    main()

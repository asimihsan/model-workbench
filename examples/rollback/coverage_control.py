"""Prepare and optionally verify the Rollback walkthrough's blocked-delivery case."""

import argparse
import hashlib
import json
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODEL = HERE / "rollback.model"
MANIFEST = HERE / "branch-coverage.json"
GUARD = b"action deliver(id: MessageId) when queueCanTake("
SITE = b"Quiescent implies running == intent"


def prepare_fault(output: Path) -> tuple[Path, Path]:
    source = MODEL.read_bytes()
    manifest = json.loads(MANIFEST.read_bytes())
    [row] = manifest["probes"]
    probe = row["probe"]
    if (
        source.count(GUARD) != 1
        or source.count(SITE) != 1
        or source[probe["start"] : probe["end"]] != SITE
        or probe["source_sha256"] != hashlib.sha256(source).hexdigest()
    ):
        raise ValueError("the Rollback example and its branch selection no longer match")
    broken = source.replace(GUARD, GUARD.replace(b"when ", b"when false and "), 1)
    start = broken.index(SITE)
    probe.update(
        source_sha256=hashlib.sha256(broken).hexdigest(),
        start=start,
        end=start + len(SITE),
    )
    output.mkdir()
    model = output / "blocked.model"
    manifest_path = output / "branch-coverage.json"
    try:
        model.write_bytes(broken)
        manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
    except OSError:
        manifest_path.unlink(missing_ok=True)
        model.unlink(missing_ok=True)
        output.rmdir()
        raise
    return model, manifest_path


def verify(cli: Path, model: Path, manifest: Path, *, blocked: bool) -> None:
    checked = subprocess.run(
        [
            cli,
            "check",
            model,
            "--scenario",
            "fifo",
            "--property",
            "ConvergedWhenQuiescent",
            "--json-v1",
        ],
        capture_output=True,
        timeout=30,
        check=True,
    )
    check = json.loads(checked.stdout)
    if (
        check["schema"] != "model-workbench/check/v1"
        or check["result"]["verdict"] != "holds"
        or check["result"]["stats"]["states"] != ("3" if blocked else "6")
    ):
        raise ValueError("the ordinary FIFO invariant should hold in both models")
    quality = subprocess.run(
        [cli, "quality", model, manifest], capture_output=True, timeout=30, check=False
    )
    if quality.returncode != int(blocked):
        raise ValueError(
            f"unexpected quality exit {quality.returncode}: {quality.stderr.decode(errors='replace')}"
        )
    result = json.loads(quality.stdout)
    [row] = result["probes"]
    evidence = row["evidence"]
    observed = evidence["branches"]
    if (
        result["schema"] != "model-workbench/quality/v3"
        or result["source_sha256"] != check["source_sha256"]
        or result["status"] != "complete"
        or row["status"] != "complete"
        or row["judgement"] != ("unmet" if blocked else "met")
        or row["reason"] != ("branch_missing" if blocked else None)
        or evidence["result"]["verdict"] != "holds"
        or evidence["result"]["states"] != check["result"]["stats"]["states"]
        or observed["exhaustive"] is not True
        or observed["entered_arms"] != ([0] if blocked else [0, 1])
    ):
        raise ValueError("quality did not distinguish blocked delivery from the working case")
    print(f"{model.name}: holds, coverage {row['judgement']}, visits {observed['entered_arms']}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory for the faulted model and probes")
    parser.add_argument(
        "--verify-cli", type=Path, help="also execute the working and blocked checks"
    )
    args = parser.parse_args()
    model, manifest = prepare_fault(args.output)
    if args.verify_cli is not None:
        cli = args.verify_cli.resolve(strict=True)
        verify(cli, MODEL, MANIFEST, blocked=False)
        verify(cli, model, manifest, blocked=True)
    else:
        print(f"Wrote {model} and {manifest}")


if __name__ == "__main__":
    main()

"""Export proven SQLite captures to the external recording contract and rerun the CLI."""

import argparse
import json
import subprocess
import sys
from pathlib import Path

from recording_exports import inbox, replay_identity
from recording_exports.contract import Export, Json, digest, encode, load, require


def validate_engine(
    binary: Path,
    source: Path,
    scenario: str,
    property_name: str,
    revision: str,
    source_sha256: str,
) -> Json:
    verification = subprocess.run(
        [binary, "check", source, "--scenario", scenario, "--property", property_name, "--json-v1"],
        capture_output=True,
        timeout=60,
        check=True,
    )
    report = json.loads(verification.stdout)
    engine = report["engine"]
    result = report["result"]
    selection = result["selection"]
    require(
        engine["revision"] == revision
        and report["source_sha256"] == source_sha256
        and selection["scenario"] == scenario
        and selection["property"] == property_name
        and result["verdict"] == "holds",
        "export check CLI did not come from the exact model checkout",
    )
    return engine


def verify(
    binary: Path,
    source: Path,
    mapping_path: Path,
    normalized: Path,
    fixture: Export,
) -> bytes:
    executed = subprocess.run(
        [
            binary,
            "check-recording",
            source,
            "--scenario",
            fixture.recording["scenario"],
            "--mapping",
            mapping_path,
            "--recording",
            normalized,
            "--json",
        ],
        capture_output=True,
        timeout=60,
        check=False,
    )
    code = {"matched": 0, "mismatch": 1, "unresolved": 3}[fixture.outcome]
    if executed.returncode != code:
        raise ValueError(
            f"{fixture.name}: check-recording exited {executed.returncode}: "
            f"{executed.stderr.decode(errors='replace').strip()}"
        )
    result = json.loads(executed.stdout)
    outcome = result["result"]
    position = outcome["steps"] if code == 0 else outcome["step"]
    require(
        result["schema"] == "model-workbench/recording-check/v1"
        and result["scenario"] == fixture.recording["scenario"]
        and result["property"] == fixture.recording["property"]
        and result["instance"] == fixture.recording["instance"]
        and result["source_sha256"] == fixture.recording["source_sha256"]
        and result["mapping_sha256"] == fixture.recording["mapping_sha256"]
        and result["recording_sha256"] == digest(normalized.read_bytes())
        and result["implementation_revision"] == fixture.recording["implementation_revision"]
        and result["completion"] == fixture.recording["completion"]
        and outcome["status"] == fixture.outcome
        and (code != 3 or outcome["reason"] == "interrupted")
        and position == fixture.position,
        f"{fixture.name}: external recording and original comparator disagree",
    )
    return executed.stdout


def run(
    kind: str,
    source: Path,
    raw_path: Path,
    revision: str,
    output: Path,
    binary: Path | None,
) -> Json:
    raw, raw_sha256 = load(raw_path)
    source_sha256 = digest(source.read_bytes())
    if kind == "inbox":
        mapping, fixtures = inbox.exports(raw, source_sha256, revision)
    else:
        mapping, fixtures = replay_identity.exports(raw, source_sha256, revision, raw_path)
    engine = None
    frontier_sha256 = None
    if binary is not None:
        scenario, property_name = (
            ("Safe", "AtMostOnce") if kind == "inbox" else ("Bound", "CursorWithinReplay")
        )
        engine = validate_engine(binary, source, scenario, property_name, revision, source_sha256)
        if kind == "replay-identity":
            frontier, frontier_sha256 = load(raw_path.parent / "frontier.json")
            require(
                frontier["schema"] == "model-workbench/replay-identity-frontier/v1"
                and frontier["revision"] == revision
                and frontier["source_sha256"] == source_sha256
                and frontier["recording_sha256"] == raw_sha256
                and frontier["bound"]["outcome"] == "matched"
                and frontier["bound"]["step"] == fixtures[0].position
                and frontier["unbound_contrast"]["outcome"] == "mismatch"
                and frontier["unbound_contrast"]["step"] == fixtures[1].position,
                "recording export and native Replay Identity frontier disagree",
            )
    output.mkdir(parents=True)
    mapping_path = output / "mapping.json"
    mapping_bytes = encode(mapping)
    mapping_path.write_bytes(mapping_bytes)
    mapping_sha256 = digest(mapping_bytes)
    cases = []
    for fixture in fixtures:
        normalized = output / f"{fixture.name}.recording.json"
        fixture.recording["mapping_sha256"] = mapping_sha256
        normalized.write_bytes(encode(fixture.recording))
        case = {
            "name": fixture.name,
            "receiver": fixture.receiver,
            "origin_scenario": fixture.origin_scenario,
            "origin_property": fixture.origin_property,
            "scenario": fixture.recording["scenario"],
            "property": fixture.recording["property"],
            "file": normalized.name,
            "sha256": digest(normalized.read_bytes()),
            "expected_outcome": fixture.outcome,
            "expected_position": fixture.position,
        }
        if binary is not None:
            report = output / f"{fixture.name}.check.json"
            report.write_bytes(verify(binary, source, mapping_path, normalized, fixture))
            case |= {"report": report.name, "report_sha256": digest(report.read_bytes())}
        cases.append(case)
    manifest = {
        "status": "verified" if binary is not None else "exported",
        "kind": kind,
        "revision": revision,
        "engine": engine,
        "source_sha256": source_sha256,
        "capture_sha256": raw_sha256,
        "frontier_receipt_sha256": frontier_sha256,
        "mapping_sha256": mapping_sha256,
        "cases": cases,
    }
    (output / "manifest.json").write_bytes(encode(manifest))
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=("inbox", "replay-identity"))
    parser.add_argument("--source", required=True, type=Path)
    parser.add_argument("--capture", required=True, type=Path)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--workbench", type=Path)
    args = parser.parse_args()
    try:
        result = run(
            args.kind,
            args.source,
            args.capture,
            args.revision,
            args.output,
            args.workbench.resolve(strict=True) if args.workbench is not None else None,
        )
    except subprocess.TimeoutExpired as error:
        print(f"recording export unresolved: {error}", file=sys.stderr)
        return 3
    except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError) as error:
        print(f"recording export: {error}", file=sys.stderr)
        return 2
    print(encode(result).decode(), end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())

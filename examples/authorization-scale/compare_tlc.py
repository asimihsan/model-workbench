# SPDX-License-Identifier: MPL-2.0
"""Compare the native Tiny authorization checks with pinned TLC evidence."""

import argparse
import hashlib
import json
import subprocess
from dataclasses import asdict, dataclass
from pathlib import Path

from check_tlc import MODEL, QUERIES, TLC_SHA256
from generate import LEVELS, source_for

REACHABILITY = {
    "NoIntendedGrant": "IntendedGrant",
    "NoStaleViewerAfterRemoval": "StaleViewerAfterRemoval",
}


@dataclass(frozen=True)
class Observation:
    verdict: str
    witness_steps: int | None


def tlc_observations(directory: Path) -> dict[tuple[str, str], Observation]:
    observations: dict[tuple[str, str], Observation] = {}
    model_digest = hashlib.sha256(MODEL.read_bytes()).hexdigest()
    for line in (directory / "screen.jsonl").read_text().splitlines():
        row = json.loads(line)
        if (
            row["scope"] != asdict(LEVELS["tiny"])
            or row["source_sha256"] != model_digest
            or row["jar_sha256"] != TLC_SHA256
        ):
            raise ValueError("TLC evidence has a different source, scope, or tool")
        invariant, depth = row["invariant"], row["witness_steps"]
        verdict = row["outcome"]
        if verdict not in {"holds", "violation"} or (depth is None) != (verdict == "holds"):
            raise ValueError(f"TLC did not finish {invariant} with the expected evidence")
        prop = REACHABILITY.get(invariant)
        if prop is not None:
            verdict = "found" if verdict == "violation" else "unreachable"
        if (row["policy"], invariant) == ("Repaired", "AuthorizationSafe") and (
            row["distinct_states"],
            row["states_generated"],
            row["queued_states"],
        ) != (93, 145, 0):
            raise ValueError("TLC evidence has a different repaired graph")
        key = row["policy"], prop or invariant
        if key in observations:
            raise ValueError(f"Duplicate TLC observation {key}")
        observations[key] = Observation(verdict, depth)
    expected = {
        (query.policy, REACHABILITY.get(query.invariant, query.invariant)) for query in QUERIES
    }
    if observations.keys() != expected:
        raise ValueError("TLC evidence does not cover the Tiny queries")
    return observations


def native_observations(
    cli: Path,
    revision: str,
    directory: Path,
) -> dict[tuple[str, str], Observation]:
    source = directory / "tiny.model"
    source.write_text(source_for(LEVELS["tiny"]), encoding="utf-8")
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    traces = directory / "traces"
    result = subprocess.run(
        [
            cli,
            "check",
            source,
            "--all",
            "--json-v1",
            "--work-limit",
            "5000000",
            "--trace-dir",
            traces,
        ],
        capture_output=True,
        text=True,
        check=True,
        timeout=30,
    )
    (directory / "workbench.json").write_text(result.stdout, encoding="utf-8")
    report = json.loads(result.stdout)
    if (
        report["schema"] != "model-workbench/check-all/v1"
        or report["engine"]["revision"] != revision
        or report["source_sha256"] != digest
        or report["diagnostic"] is not None
    ):
        raise ValueError("Workbench did not check the requested source and revision")
    observations: dict[tuple[str, str], Observation] = {}
    expected_keys = {
        (query.policy, REACHABILITY.get(query.invariant, query.invariant)) for query in QUERIES
    }
    for row in report["rows"]:
        query, check, receipt = row["query"], row["result"], row["trace"]
        key = query["scenario"], query["property"]
        if (
            row["status"] != "checked"
            or row["diagnostic"] is not None
            or key in observations
            or key not in expected_keys
        ):
            raise ValueError(f"Invalid Workbench result {key}")
        selection = check["selection"]
        if (selection["scenario"], selection["property"]) != key:
            raise ValueError(f"Workbench result selection does not match {key}")
        if key == ("Repaired", "AuthorizationSafe") and (
            check["stats"]["states"],
            check["stats"]["named_edges"],
        ) != ("93", "144"):
            raise ValueError("Workbench evidence has a different repaired graph")
        depth = None
        if check["verdict"] in {"violation", "found"}:
            name = f"{key[0]}-{key[1]}.trace.json"
            trace = traces / name
            if receipt["status"] != "saved" or receipt["name"] != name:
                raise ValueError(f"Workbench trace receipt does not match {key}")
            raw = trace.read_bytes()
            if hashlib.sha256(raw).hexdigest() != receipt["sha256"]:
                raise ValueError(f"Workbench trace digest does not match {key}")
            envelope = json.loads(raw)
            payload = envelope["payload"]
            if (
                envelope["version"] != 1
                or payload["source_sha256"] != digest
                or (payload["scenario"], payload["property"]) != key
            ):
                raise ValueError(f"Workbench trace identity does not match {key}")
            subprocess.run(
                [cli, "replay", source, trace], capture_output=True, check=True, timeout=20
            )
            depth = len(payload["witness"]["steps"])
        observations[key] = Observation(check["verdict"], depth)
    return observations


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("workbench", type=Path)
    parser.add_argument("revision")
    args = parser.parse_args()
    tlc = tlc_observations(args.evidence)
    workbench = native_observations(args.workbench.resolve(), args.revision, args.evidence)
    if workbench.keys() != tlc.keys():
        raise ValueError("Workbench and TLC checked different Tiny queries")
    for key, result in workbench.items():
        if result != tlc[key]:
            raise ValueError(f"{key} differs between Workbench {result} and TLC {tlc[key]}")
    print(f"Workbench and TLC agreed on {len(workbench)} Tiny queries and all witness depths")


if __name__ == "__main__":
    main()

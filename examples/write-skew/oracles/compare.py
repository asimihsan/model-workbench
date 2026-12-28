"""Verify complete TLC graphs and native checks for the write-skew example."""

import argparse
import hashlib
import json
import subprocess
from dataclasses import replace
from pathlib import Path
from typing import TypedDict

from oracle import POLICIES, WORKERS, Edge, State, Witness, Worker, graph, parse_dot, tlc_witness

EXPECTED_HOLDS = {
    ("Snapshot", "WholeGraph"),
    ("ReadValidated", "WholeGraph"),
    ("ReadValidated", "SomeOnline"),
}
EXPECTED_WITNESSES = {
    ("Snapshot", "SomeOnline"): ("violation", 4),
    ("Snapshot", "HasCommit"): ("found", 2),
    ("ReadValidated", "HasCommit"): ("found", 2),
    ("ReadValidated", "BothReading"): ("found", 2),
    ("ReadValidated", "StaleReadAbortAda"): ("found", 4),
    ("ReadValidated", "StaleReadAbortBen"): ("found", 4),
    ("ReadValidated", "OfflineReadAbort"): ("found", 4),
}


class Atom(TypedDict):
    name: str
    sort: str


class Value[T](TypedDict):
    kind: str
    value: T


class MapBinding(TypedDict):
    name: str
    value: Value[list[tuple[Value[Atom], Value[bool | Atom]]]]


class Argument(TypedDict):
    value: Value[Atom]


class Step(TypedDict):
    action: str
    arguments: list[Argument]
    destination: list[MapBinding]


class TraceWitness(TypedDict):
    initial: list[MapBinding]
    steps: list[Step]


class PolicyBinding(TypedDict):
    name: str
    value: Value[bool]


class Selection(TypedDict):
    model: str
    scenario: str
    property: str
    bindings: list[PolicyBinding]


def member(value: Value[Atom]) -> str:
    if (
        value["kind"] != "atom"
        or value["value"]["sort"] != "Worker"
        or value["value"]["name"] not in WORKERS
    ):
        raise ValueError("Unexpected worker in the native witness")
    return value["value"]["name"]


def decode_state(entries: list[MapBinding]) -> State:
    maps: dict[str, dict[str, Value[bool | Atom]]] = {}
    for entry in entries:
        name, value = entry["name"], entry["value"]
        if name in maps or value["kind"] != "map" or len(value["value"]) != 2:
            raise ValueError("Malformed native write-skew state map")
        maps[name] = {member(key): item for key, item in value["value"]}
    if maps.keys() != {"online", "sawOnline", "phase"}:
        raise ValueError("Unexpected native state bindings")
    decoded = []
    for worker in WORKERS:
        online, saw, phase = (maps[field][worker] for field in ("online", "sawOnline", "phase"))
        if (
            online["kind"] != "bool"
            or not isinstance(online["value"], bool)
            or saw["kind"] != "bool"
            or not isinstance(saw["value"], bool)
            or phase["kind"] != "atom"
            or not isinstance(phase["value"], dict)
            or phase["value"]["sort"] != "Phase"
        ):
            raise ValueError("Unexpected native worker state types")
        decoded.append(Worker(online["value"], saw["value"], phase["value"]["name"]))
    return decoded[0], decoded[1]


def verify_selection(selection: Selection, key: tuple[str, str]) -> None:
    bindings = selection["bindings"]
    if (
        (selection["model"], selection["scenario"], selection["property"]) != ("WriteSkew", *key)
        or len(bindings) != 1
        or bindings[0]["name"] != "validateRead"
        or bindings[0]["value"]["kind"] != "bool"
        or bindings[0]["value"]["value"] is not (key[0] == "ReadValidated")
    ):
        raise ValueError(f"Native write-skew selection identity differs: {key}")


def native_witness(path: Path, key: tuple[str, str], source_sha256: str) -> Witness:
    envelope = json.loads(path.read_text())
    payload = envelope["payload"]
    if envelope["version"] != 1 or payload["source_sha256"] != source_sha256:
        raise ValueError(f"Native witness source identity differs: {key}")
    verify_selection(payload, key)
    wire: TraceWitness = payload["witness"]
    initial = state = decode_state(wire["initial"])
    steps: list[Edge] = []
    for step in wire["steps"]:
        target = decode_state(step["destination"])
        (argument,) = step["arguments"]
        steps.append((state, step["action"], member(argument["value"]), target))
        state = target
    return Witness(initial, tuple(steps))


def reached(property_name: str, state: State) -> bool:
    if property_name == "SomeOnline":
        return not any(worker.online for worker in state)
    if property_name == "HasCommit":
        return any(worker.phase == "Committed" for worker in state)
    if property_name == "BothReading":
        return all(worker.phase == "Reading" for worker in state)
    if property_name == "OfflineReadAbort":
        return any(worker.phase == "Aborted" and not worker.saw_online for worker in state)
    who = property_name.removeprefix("StaleReadAbort")
    index = WORKERS.index(who)
    return (
        state[index].phase == "Aborted" and state[index].saw_online and not state[1 - index].online
    )


def verify_reference(output: Path, policy: str) -> tuple[dict[State, int], set[Edge]]:
    depths, edges = graph(policy == "ReadValidated")
    if parse_dot(output / f"{policy}.dot") != (set(depths), edges):
        raise ValueError(f"Complete TLC and Python graphs differ for {policy}")
    expected = (13, 14) if policy == "Snapshot" else (14, 14)
    if (len(depths), len(edges)) != expected:
        raise ValueError(f"Unexpected reference graph size for {policy}")
    violations = [d for s, d in depths.items() if reached("SomeOnline", s)]
    if policy == "Snapshot":
        shortest = min(violations)
        witness = tlc_witness(output / "Snapshot-Invariant.json")
        final = witness.check(edges, depths)
        if shortest != 4 or len(witness.steps) != shortest or not reached("SomeOnline", final):
            raise ValueError("TLC did not produce the shortest write-skew violation")
        first = witness.steps[0]
        tampered = replace(
            witness, steps=((first[0], "abort", first[2], first[3]), *witness.steps[1:])
        )
        try:
            tampered.check(edges, depths)
        except ValueError as error:
            if "edge absent" not in str(error):
                raise
        else:
            raise ValueError("The reference comparison accepted a tampered first action")
    elif violations:
        raise ValueError("The complete validated graph admits a violation")
    return depths, edges


def run(cli: Path, *args: str | Path) -> str:
    process = subprocess.run([cli, *args], text=True, capture_output=True, check=False, timeout=30)
    if process.returncode:
        raise ValueError(f"Workbench {args[0]} failed with {process.returncode}: {process.stderr}")
    return process.stdout


def qualify(output: Path, cli: Path, revision: str) -> None:
    source = Path(__file__).resolve().parents[1] / "write_skew.model"
    source_sha256 = hashlib.sha256(source.read_bytes()).hexdigest()
    traces = output / "traces"
    traces.mkdir()
    native = run(cli, "check", source, "--all", "--json-v1", "--trace-dir", traces)
    (output / "workbench.json").write_text(native)
    doc = json.loads(native)
    if (
        doc["schema"] != "model-workbench/check-all/v1"
        or doc["model"] != "WriteSkew"
        or doc["engine"]["revision"] != revision
        or doc["diagnostic"] is not None
        or doc["source_sha256"] != source_sha256
    ):
        raise ValueError("Workbench batch provenance differs from the selected run")

    graphs = {policy: verify_reference(output, policy) for policy in POLICIES}
    expected = EXPECTED_HOLDS | EXPECTED_WITNESSES.keys()
    seen: set[tuple[str, str]] = set()
    for row in doc["rows"]:
        scenario, property_name = row["query"]["scenario"], row["query"]["property"]
        key = scenario, property_name
        if (
            key in seen
            or key not in expected
            or row["status"] != "checked"
            or row["diagnostic"] is not None
        ):
            raise ValueError(f"Unexpected native write-skew query result: {key}")
        seen.add(key)
        result = row["result"]
        verify_selection(result["selection"], key)
        verdict, distance = EXPECTED_WITNESSES.get(key, ("holds", 0))
        if result["coverage"] != "labeled" or result["verdict"] != verdict:
            raise ValueError(f"Unexpected verdict or coverage: {key}")
        depths, edges = graphs[scenario]
        if property_name == "WholeGraph":
            counts = int(result["stats"]["states"]), int(result["stats"]["named_edges"])
            if counts != (len(depths), len(edges)):
                raise ValueError(f"Incomplete native graph or different counts: {key}")
        if not distance:
            if result["has_witness"] or row["trace"]["status"] != "unavailable":
                raise ValueError(f"Unexpected witness: {key}")
            continue
        name = f"{scenario}-{property_name}.trace.json"
        path = traces / name
        receipt = row["trace"]
        if (
            receipt["status"] != "saved"
            or receipt["name"] != name
            or receipt["sha256"] != hashlib.sha256(path.read_bytes()).hexdigest()
        ):
            raise ValueError(f"Invalid native witness receipt: {key}")
        replay = run(cli, "replay", source, path)
        path.with_suffix(".replay.txt").write_text(replay)
        witness = native_witness(path, key, source_sha256)
        final = witness.check(edges, depths)
        minimum = min(d for s, d in depths.items() if reached(property_name, s))
        if (
            len(witness.steps) != distance
            or distance != minimum
            or not reached(property_name, final)
        ):
            raise ValueError(
                f"Native witness does not establish the shortest requested endpoint: {key}"
            )

    if seen != expected:
        raise ValueError(f"Missing write-skew checks: {expected - seen}")
    for policy, (depths, edges) in graphs.items():
        print(f"{policy}: verified {len(depths)} states and {len(edges)} named edges")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("workbench", type=Path)
    parser.add_argument("revision")
    args = parser.parse_args()
    qualify(args.output.resolve(strict=True), args.workbench.resolve(strict=True), args.revision)


if __name__ == "__main__":
    main()

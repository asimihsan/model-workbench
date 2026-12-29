"""Cross-check the tutorial's fixed decision schedule with pinned Apalache."""

import argparse
import json
import os
import shutil
import subprocess
from collections.abc import Callable
from dataclasses import asdict
from pathlib import Path
from typing import Any

from check_apalache import JAR_SHA256, VERSION, Case, bounded_result, sha256
from check_one_round import require
from check_tlc import TLC_SHA256, Query
from check_two_rounds import MODEL, SETTINGS
from measure_process import run_process
from schedule_graph import check_graph
from scheduled_oracle import NODES, UNCERTAIN, VALUES, Setting, State, edges, initial
from verify_apalache_trace import decode_integer

MODULE = MODEL.with_name("DecisionSchedule.tla")
BASE = "OriginalDecisionSchedule"
MUTANT = "RelaxedDecision"
CASES = (
    Case(Query(BASE, "Agreement"), 30),
    Case(Query(BASE, "NobodyDecides"), 26, True),
    Case(Query(MUTANT, "Agreement"), 25),
    Case(Query(MUTANT, "Agreement"), 26, True),
)


def failed(state: State, invariant: str) -> bool:
    if invariant == "Agreement":
        return set(VALUES).issubset(state.decision)
    require(invariant == "NobodyDecides", "Unexpected invariant")
    return any(value != UNCERTAIN for value in state.decision)


def first_failure(setting: Setting, invariant: str) -> int | None:
    frontier = {initial(setting)}
    for depth in range(31):
        require(bool(frontier), "Schedule ended before all responses")
        if any(failed(state, invariant) for state in frontier):
            return depth
        frontier = {target for state in frontier for target in edges(setting, state).values()}
    require(not frontier, "Unexpected transitions after round two")
    return None


def votes(value: object) -> tuple[str, ...]:
    if not isinstance(value, dict) or set(value) != {"#map"}:
        raise ValueError("Expected ITF vote map")
    pairs = value["#map"]
    if not isinstance(pairs, list) or len(pairs) != 5:
        raise ValueError("Expected five correct replicas")
    result = {}
    for pair in pairs:
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError("Expected ITF function entry")
        key, vote = map(decode_integer, pair)
        require(1 <= key <= 5 and key not in result and vote <= 2, "Invalid voter or vote")
        result[key] = (*VALUES, UNCERTAIN)[vote]
    return tuple(result[i] for i in range(1, 6))


def read_trace(data: bytes) -> dict[str, Any]:
    def unique(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        fields = dict(pairs)
        require(len(fields) == len(pairs), "Duplicate ITF key")
        return fields

    return json.loads(data, object_pairs_hook=unique)


def decode(raw: dict[str, Any], index: int, setting: Setting) -> State:
    require(
        set(raw)
        == {"#meta", "step", "DecisionVotes", "decisions", "endorsements", "estimates", "repeated"},
        "Unexpected ITF state fields",
    )
    position = raw["#meta"]["index"]
    require(type(position) is int and position == index, "Wrong ITF index")
    require(
        decode_integer(raw["step"]) == index
        and decode_integer(raw["DecisionVotes"]) == setting.decide
        and type(raw["repeated"]) is bool,
        "Wrong step, decision threshold or repeated flag",
    )
    phase = ("Proposals", "Endorsements", "Responses")[(index % 15) // 5]
    order = "BACDE" if index >= 25 else NODES
    return State(
        1 if index < 15 else 2,
        "Finished" if index == 30 else phase,
        "A" if index == 30 else order[index % 5],
        votes(raw["estimates"]),
        votes(raw["endorsements"]),
        votes(raw["decisions"]),
        raw["repeated"],
    )


def verify_trace(trace: dict[str, Any], case: Case) -> list[tuple[str, ...]]:
    setting = SETTINGS[case.query.policy]
    states = trace["states"]
    require(
        trace["params"] == ["DecisionVotes"]
        and sorted(trace["vars"]) == ["decisions", "endorsements", "estimates", "repeated", "step"]
        and len(states) == case.length + 1,
        "Wrong Apalache witness inventory",
    )
    current = initial(setting)
    require(decode(states[0], 0, setting) == current, "Initial state differs")
    actions = []
    for index, raw in enumerate(states[1:], 1):
        successor = decode(raw, index, setting)
        calls = [call for call, target in edges(setting, current).items() if target == successor]
        require(len(calls) == 1, f"Illegal receive or vote at step {index}")
        require(not failed(current, case.query.invariant), "Witness continues past a failure")
        actions.append(calls[0])
        current = successor
    require(failed(current, case.query.invariant), "Trace does not refute the invariant")
    return actions


def run_case(java: Path, jar: Path, root: Path, case: Case) -> dict[str, object]:
    scenario, invariant = case.query.policy, case.query.invariant
    setting = SETTINGS[scenario]
    depth = first_failure(setting, invariant)
    require(
        (depth == case.length if case.violation else depth is None or depth > case.length),
        "Independent oracle disagrees with expected bound",
    )
    folder = root / f"{scenario}-{invariant}-{case.length}"
    folder.mkdir()
    module = folder / MODULE.name
    shutil.copyfile(MODULE, module)
    config = folder / "case.cfg"
    config.write_text(
        f"CONSTANT DecisionVotes = {setting.decide}\nINIT Init\nNEXT Next\n"
        f"CHECK_DEADLOCK FALSE\nINVARIANT {invariant}\n",
        encoding="utf-8",
    )
    digest = sha256(config)
    stats = run_process(
        [
            java,
            "--sun-misc-unsafe-memory-access=allow",
            "-XX:ActiveProcessorCount=1",
            "-Xmx512m",
            f"-Djava.io.tmpdir={folder}",
            "-jar",
            jar,
            "--out-dir=./checker",
            "check",
            "--config=case.cfg",
            f"--length={case.length}",
            module.name,
        ],
        folder,
        folder / "stdout",
        folder / "stderr",
        60,
        768 * 1024,
    )
    require(stats.limit is None, f"{folder.name} incomplete: {stats.limit}")
    require(sha256(module) == sha256(MODULE) and sha256(config) == digest, "Changed checker input")
    stdout = (folder / "stdout").read_text(encoding="utf-8")
    require(f"APALACHE version: {VERSION} " in stdout, "Unexpected Apalache version")
    outcome = bounded_result(stdout, stats.exit_code, case)
    require((outcome == "violation") == case.violation, f"Unexpected result for {folder.name}")
    traces = list((folder / "checker").rglob("violation1.itf.json"))
    require(len(traces) == int(case.violation), "Unexpected trace count")
    actions = verify_trace(read_trace(traces[0].read_bytes()), case) if traces else None
    return {
        "scenario": scenario,
        "threshold": setting.decide,
        "invariant": invariant,
        "length": case.length,
        "outcome": outcome,
        "oracle_first_failure": depth,
        "measurement": asdict(stats),
        "actions": actions,
        "config_sha256": digest,
        "trace_sha256": sha256(traces[0]) if traces else None,
    }


def main(challenge: Callable[[Path], dict[str, int]]) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--tlc", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    java, jar = args.java.resolve(strict=True), args.jar.resolve(strict=True)
    tlc = args.tlc.resolve(strict=True)
    require(sha256(tlc) == TLC_SHA256, "Wrong TLC jar")
    require(sha256(jar) == JAR_SHA256, "Wrong Apalache jar")
    os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})
    root = args.output.resolve()
    root.mkdir(parents=True)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, timeout=10).strip()
    require(revision == args.revision, "Wrong checkout revision")
    checkout = Path.cwd()
    sources = (
        MODEL,
        MODULE,
        Path(__file__),
        checkout / "mise-tasks/oracle/ben-or",
        *(
            checkout / "examples/authorization-scale" / name
            for name in (
                "check_apalache.py",
                "check_tlc.py",
                "verify_apalache_trace.py",
                "measure_process.py",
            )
        ),
        *(
            MODEL.with_name(name)
            for name in (
                "scheduled_oracle.py",
                "check_two_rounds.py",
                "schedule_graph.py",
                "schedule_controls.py",
                "check_one_round.py",
            )
        ),
    )
    inputs = {}
    for source in sources:
        relative = source.relative_to(checkout)
        require(
            subprocess.check_output(["git", "show", f"{revision}:{relative}"], timeout=10)
            == source.read_bytes(),
            f"Uncommitted input {relative}",
        )
        inputs[source.name] = sha256(source)
    graphs = {
        scenario: check_graph(java, tlc, root, MODULE, SETTINGS[scenario])
        for scenario in (BASE, MUTANT)
    }
    results = []
    for case in CASES:
        result = run_case(java, jar, root, case)
        print(
            result["scenario"], result["invariant"], result["length"], result["outcome"], flush=True
        )
        results.append(result)
    require(
        all(sha256(source) == inputs[source.name] for source in sources),
        "Changed comparison source",
    )
    receipt = {
        "controls": challenge(root),
        "tlc_sha256": TLC_SHA256,
        "graphs": graphs,
        "revision": revision,
        "sources": inputs,
        "version": VERSION,
        "jar_sha256": JAR_SHA256,
        "java_sha256": sha256(java),
        "results": results,
    }
    (root / "results.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")

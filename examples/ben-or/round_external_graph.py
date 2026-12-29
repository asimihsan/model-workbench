"""Check the generalized TLA+ round graph against the independent receive histories."""

import argparse
import json
import re
from collections import Counter
from pathlib import Path
from typing import TypedDict

from check_apalache import sha256
from check_one_round import require
from check_rounds import SCOPES
from check_tlc import TLC_SHA256
from delayed_oracle import NODES, UNKNOWN
from measure_process import run_process
from round_oracle import EMPTY, History, Scope, decisions, observations, successors

MODULE = Path(__file__).with_name("ReplicaRounds.tla")
CASES = ("TwoFree", "WeakTwo", "ThreeFree", "WeakThree")
FIELDS = ("first", "secondVotes", "second", "thirdVotes", "third")
VOTES = ("Zero", "One", UNKNOWN, None)
QUOTED = r'"(?:[^"\\]|\\.)*"'
NODE = re.compile(rf"(-?\d+) \[label=({QUOTED})(?:,style = filled\]|,tooltip={QUOTED}\];)")
EDGE = re.compile(r'(-?\d+) -> (-?\d+) \[label="",color="black",fontcolor="black"\];')
ROW = re.compile(r"/\\ ([A-Za-z]+) = <<([0-3](?:, [0-3]){4})>>")


class GraphEvidence(TypedDict):
    states: int
    named_edges: int
    maximum_named_depth: int
    first_decision_depth: int | None
    earliest_findings: dict[str, int]
    terminal_decisions: dict[str, int]


def decode(label: str, scope: Scope) -> History:
    variables: dict[str, tuple[int, ...]] = {}
    for line in label.splitlines():
        field = ROW.fullmatch(line)
        if field is None:
            raise ValueError("Unexpected TLC round state")
        name, values = field.groups()
        require(name not in variables, "Duplicate TLC variable")
        variables[name] = tuple(map(int, values.split(", ")))
    return decode_columns(variables, scope)


def decode_columns(variables: dict[str, tuple[int, ...]], scope: Scope) -> History:
    require(set(variables) == {*FIELDS, "decision"}, "Unexpected round variable inventory")
    require(
        all(
            len(column) == len(NODES) and all(0 <= v < len(VOTES) for v in column)
            for column in variables.values()
        ),
        "Round columns must contain one known value per correct replica",
    )
    records: list[tuple[str, ...]] = []
    for ordinal in range(len(NODES)):
        record = []
        pending = False
        for i, field_name in enumerate(FIELDS):
            value = VOTES[variables[field_name][ordinal]]
            if value is None:
                pending = True
            else:
                require(not pending and i < 2 * scope.rounds - 1, "Invalid round history")
                record.append(value)
        records.append(tuple(record))
    history = tuple(records)
    reference = decisions(history, scope)
    observed = [VOTES[entry] for entry in variables["decision"]]
    require(
        observed == [reference[node][1] if node in reference else None for node in NODES],
        "TLA+ decision differs from the receive history",
    )
    return history


def compare_graph(path: Path, scope: Scope) -> GraphEvidence:
    nodes: dict[int, History] = {}
    edges: dict[int, set[int]] = {}
    touched: set[int] = set()
    with path.open(encoding="utf-8") as stream:
        header = (
            "strict digraph DiskGraph {",
            "node [shape=box,style=rounded]",
            "nodesep=0.35;",
            "subgraph cluster_graph {",
            'color="white";',
        )
        require(
            tuple(stream.readline().strip() for _ in header) == header, "Wrong TLC graph header"
        )
        for raw in stream:
            line = raw.strip()
            if line == "}":
                break
            if match := EDGE.fullmatch(line):
                source, target = map(int, match.groups())
                targets = edges.setdefault(source, set())
                require(target not in targets, "Duplicate TLC edge")
                targets.add(target)
                touched.add(target)
            elif match := NODE.fullmatch(line):
                number = int(match[1])
                require(number not in nodes, "Duplicate TLC state ID")
                nodes[number] = decode(json.loads(match[2]), scope)
            elif not re.fullmatch(r"\{rank = same;(?:\s*-?\d+;)*\}", line):
                raise ValueError("Malformed TLC graph row")
        else:
            raise ValueError("Missing TLC subgraph closure")
        require(
            stream.readline().strip() == "}" and all(not line.strip() for line in stream),
            "Incomplete or trailing TLC graph",
        )
    require(len(set(nodes.values())) == len(nodes), "Duplicate TLC state")
    require(set(edges) | touched <= nodes.keys(), "Undeclared TLC state")
    require(
        [nodes[seed] for seed in sorted(nodes.keys() - touched)] == [EMPTY],
        "Unexpected initial state or disconnected TLC graph",
    )

    first: dict[str, int] = {}
    first_decision = None
    terminal: Counter[tuple[str, ...]] = Counter()
    maximum_depth = (2 * scope.rounds - 1) * len(NODES)
    for number, state in nodes.items():
        depth = sum(map(len, state))
        expected = list(successors(state, scope).values())
        actual = edges.get(number, set())
        require(
            len(actual) == len(expected) and {nodes[target] for target in actual} == set(expected),
            "TLA+ successors differ from the receive histories",
        )
        for finding in observations(state, scope):
            first[finding] = min(first.get(finding, depth), depth)
        committed = decisions(state, scope)
        if committed:
            first_decision = depth if first_decision is None else min(first_decision, depth)
        if not actual:
            require(depth == maximum_depth, "A run ended before the fixed horizon")
            terminal[tuple(sorted({v for _, v in committed.values()}))] += 1
    return {
        "states": len(nodes),
        "named_edges": sum(map(len, edges.values())),
        "maximum_named_depth": maximum_depth,
        "first_decision_depth": first_decision,
        "earliest_findings": first,
        "terminal_decisions": {",".join(bits) or "none": count for bits, count in terminal.items()},
    }


def export_graph(
    java: Path, tlc: Path, folder: Path, scope: Scope, source: str
) -> tuple[Path, Path, str]:
    folder.mkdir()
    (folder / MODULE.name).write_text(source, encoding="utf-8")
    config = folder / "case.cfg"
    config.write_text(
        f"CONSTANTS Rounds = {scope.rounds}\n"
        f"          FreeCount = {scope.free}\n"
        f"          DecisionVotes = {scope.threshold}\n"
        "INIT Init\nNEXT Next\nCHECK_DEADLOCK FALSE\n",
        encoding="utf-8",
    )
    stdout, stderr, graph = (
        folder / file for file in ("check.stdout", "check.stderr", "graph.dot")
    )
    result = run_process(
        [
            java,
            "-Xmx512m",
            "-XX:ActiveProcessorCount=1",
            "-cp",
            tlc,
            "tlc2.TLC",
            "-workers",
            "1",
            "-config",
            config.name,
            "-metadir",
            "states",
            "-dump",
            "dot",
            graph.name,
            MODULE.stem,
        ],
        folder,
        stdout,
        stderr,
        90,
        786432,
    )
    log = stdout.read_text(encoding="utf-8")
    require(
        result.limit is None
        and result.exit_code == 0
        and "Model checking completed. No error has been found." in log,
        "TLC did not complete the round graph",
    )
    return graph, config, log


def check_counts(log: str, states: int, edges: int) -> None:
    reported = re.findall(
        r"(?m)^(\d+) states generated, (\d+) distinct states found, 0 states left on queue\.$",
        log,
    )
    require(reported == [(str(edges + 1), str(states))], "TLC counters differ from the graph")


def run_case(java: Path, tlc: Path, folder: Path, name: str, source: str) -> dict[str, object]:
    scope = SCOPES[name]
    graph, config, log = export_graph(java, tlc, folder, scope, source)
    evidence = compare_graph(graph, scope)
    check_counts(log, evidence["states"], evidence["named_edges"])
    return {
        "scope": name,
        "config_sha256": sha256(config),
        "graph_sha256": sha256(graph),
        **evidence,
    }


def check_wrong_fault(java: Path, tlc: Path, folder: Path, source: str) -> dict[str, object]:
    scope = SCOPES["ThreeFree"]
    original = "Endorsement(p, second, 1)"
    require(source.count(original) == 1, "Third-round fault site changed")
    mutant = source.replace(original, "Endorsement(p, second, 0)")
    graph, _, log = export_graph(java, tlc, folder, scope, mutant)
    check_counts(log, 36614, 81935)
    try:
        compare_graph(graph, scope)
    except ValueError as failure:
        require(
            str(failure)
            in {
                "TLA+ decision differs from the receive history",
                "TLA+ successors differ from the receive histories",
            },
            "Unexpected negative-control failure",
        )
        return {
            "states": 36614,
            "named_edges": 81935,
            "graph_sha256": sha256(graph),
            "rejection": str(failure),
        }
    raise ValueError("Wrong faulty vote escaped the semantic graph audit")


def check_malformed_graph(root: Path) -> list[str]:
    graph = root / "TwoFree" / "graph.dot"
    text = graph.read_text(encoding="utf-8")
    start = next(match[1] for line in text.splitlines() if (match := NODE.fullmatch(line.strip())))
    indented_edge = f'    {start} -> {start} [label="",color="black",fontcolor="black"];\n'
    first_edge = next(line for line in text.splitlines() if EDGE.fullmatch(line.strip()))
    rejected = []
    for name, changed, reason in (
        (
            "appended-edge",
            text.replace(first_edge, first_edge + indented_edge.strip(), 1),
            "Malformed TLC graph row",
        ),
        (
            "hidden-edge",
            text.replace('color="white";\n', 'color="white";\n' + indented_edge, 1),
            "Unexpected initial state or disconnected TLC graph",
        ),
        ("missing-closure", text.rsplit("}", 1)[0], "Incomplete or trailing TLC graph"),
    ):
        path = root / f"{name}.dot"
        path.write_text(changed, encoding="utf-8")
        try:
            compare_graph(path, SCOPES["TwoFree"])
        except ValueError as failure:
            require(str(failure) == reason, "Unexpected malformed graph rejection")
            rejected.append(name)
        else:
            raise ValueError(f"Malformed graph {name} escaped the audit")
    return rejected


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--tlc", type=Path, required=True)
    parser.add_argument("--case", choices=CASES, action="append")
    args = parser.parse_args()
    java = args.java.resolve(strict=True)
    tlc = args.tlc.resolve(strict=True)
    require(sha256(tlc) == TLC_SHA256, "Unexpected TLC binary")
    root = args.output.resolve()
    root.mkdir()
    expected = args.case or CASES
    source = MODULE.read_text(encoding="utf-8")
    identities = {
        path.name: sha256(path)
        for path in (
            MODULE,
            MODULE.with_name("replica_rounds.model"),
            MODULE.with_name("round_oracle.py"),
            MODULE.with_name("delayed_oracle.py"),
            MODULE.with_name("check_rounds.py"),
            Path(__file__),
        )
    }
    rows = [run_case(java, tlc, root / name, name, source) for name in expected]
    negative = (
        check_wrong_fault(java, tlc, root / "wrong-third-round-fault", source)
        if "ThreeFree" in expected
        else None
    )
    require(
        all(sha256(MODULE.with_name(name)) == digest for name, digest in identities.items()),
        "Round definition or checker changed during graph comparison",
    )
    record = {
        "source_sha256": identities,
        "tlc_sha256": TLC_SHA256,
        "rows": rows,
        "wrong_third_round_fault": negative,
        "malformed_graphs": check_malformed_graph(root) if "TwoFree" in expected else [],
    }
    (root / "graph-audit.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    for row in rows:
        print(f"{row['scope']}: {row['states']} states, {row['named_edges']} named transitions")
    if negative is not None:
        print("Changed third-round fault rejected despite equal graph counts")


if __name__ == "__main__":
    main()

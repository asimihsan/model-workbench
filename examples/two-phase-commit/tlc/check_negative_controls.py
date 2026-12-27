"""Check that the oracle rejects legal but irrelevant and malformed TLC paths."""

import argparse
import json
import tempfile
from pathlib import Path

from oracle import Edge, tlc_graph, verify_tlc_witness, workbench_graph


def expect_rejected(path: Path, edges: set[Edge], reason: str) -> None:
    try:
        verify_tlc_witness(path, edges, 2, True, 7)
    except ValueError as error:
        if reason not in str(error):
            raise
    else:
        raise ValueError(f"Unexpectedly accepted witness {path.name}")


def expect_bad_graph(path: Path, text: str, reason: str) -> None:
    path.write_text(text)
    try:
        tlc_graph(path, 2)
    except ValueError as error:
        if reason not in str(error):
            raise
    else:
        raise ValueError("Unexpectedly accepted a malformed TLC graph")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    output = parser.parse_args().output
    _, edges = workbench_graph(2, True)

    # The successful trace has the same length and is legal in Broken.
    # Its two committed participants do not demonstrate disagreement.
    expect_rejected(output / "CommitWitness-2.json", edges, "corresponding target")

    original = (output / "BrokenCheck-2.json").read_text()
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "tampered.json"
        trace = json.loads(original)
        first = trace["counterexample"]["action"][0]
        context = first[1]["context"]
        context["rm"] = {"r0": "r1", "r1": "r0"}[context["rm"]]
        path.write_text(json.dumps(trace))
        expect_rejected(path, edges, "absent in the oracle")

        trace = json.loads(original)
        trace["counterexample"]["action"][0][2][0] = 1
        path.write_text(json.dumps(trace))
        expect_rejected(path, edges, "endpoints disagree")

        dot = (output / "Safe-2.dot").read_text()
        graph = Path(tmp) / "tampered.dot"
        expect_bad_graph(
            graph,
            dot.replace("msgs = {}", r"msgs = {[type |-> \"Unknown\"]}", 1),
            "Unexpected TLC graph set",
        )
        expect_bad_graph(
            graph,
            dot.rstrip().removesuffix("}") + '0 -> 0 [label=""];\n}',
            "Unexpected TLC graph row",
        )
    print("TLC oracle rejected three altered witnesses and two malformed graphs")


if __name__ == "__main__":
    main()

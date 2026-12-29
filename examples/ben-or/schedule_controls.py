"""Challenge the schedule comparison with altered copies of actual checker evidence."""

import json
from pathlib import Path

from apalache_schedule import BASE, CASES, MUTANT, main, read_trace, verify_trace
from check_one_round import require
from check_two_rounds import SETTINGS
from schedule_graph import verify_graph


def challenge(root: Path) -> dict[str, int]:
    swaps = altered = malformed = 0
    # Identical graph counts must not make the two threshold policies interchangeable.
    for scenario, other in ((BASE, MUTANT), (MUTANT, BASE)):
        dot = (root / f"graph-{SETTINGS[scenario].decide}" / "graph.dot").read_text()
        try:
            verify_graph(dot, SETTINGS[other])
        except ValueError as error:
            require(str(error) == "Wrong TLC states", "Unexpected graph rejection")
            swaps += 1
        else:
            raise ValueError("Accepted another threshold's graph")

    for case in CASES:
        if not case.violation:
            continue
        folder = root / f"{case.query.policy}-{case.query.invariant}-{case.length}"
        (path,) = (folder / "checker").rglob("violation1.itf.json")
        raw = path.read_bytes()
        original = read_trace(raw)
        verify_trace(original, case)
        wrong_index = read_trace(raw)
        wrong_index["states"][4]["#meta"]["index"] = 999
        boolean_index = read_trace(raw)
        boolean_index["states"][0]["#meta"]["index"] = False
        extra = read_trace(raw)
        extra["states"][4]["extra"] = 0
        duplicate = json.dumps(original).replace(
            '"repeated": false', '"repeated": true, "repeated": false', 1
        )
        for data, reason in (
            (duplicate, "Duplicate ITF key"),
            (json.dumps(wrong_index), "Wrong ITF index"),
            (json.dumps(boolean_index), "Wrong ITF index"),
            (json.dumps(extra), "Unexpected ITF state fields"),
        ):
            try:
                verify_trace(read_trace(data.encode()), case)
            except ValueError as error:
                require(str(error) == reason, "Unexpected malformed trace rejection")
                malformed += 1
            else:
                raise ValueError("Accepted malformed ITF evidence")

        # Corrupt each destination independently. No response can set this
        # flag without first having decided the same value in an earlier round.
        for index in range(1, case.length + 1):
            trace = read_trace(raw)
            state = trace["states"][index]
            state["repeated"] = not state["repeated"]
            try:
                verify_trace(trace, case)
            except ValueError as error:
                require(
                    str(error) == f"Illegal receive or vote at step {index}",
                    "Wrong first disagreement",
                )
                altered += 1
            else:
                raise ValueError("Accepted an altered destination")
    require((swaps, altered, malformed) == (2, 52, 8), "Incomplete control inventory")
    return {"graph_swaps": swaps, "altered_steps": altered, "malformed_traces": malformed}


if __name__ == "__main__":
    main(challenge)

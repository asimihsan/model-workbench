"""Check every scheduled TLA+ vertex and directed edge against receive semantics."""

import re
import shutil
from pathlib import Path

from check_one_round import require
from measure_process import run_process
from scheduled_oracle import UNCERTAIN, VALUES, Setting, State, edges, initial

type Label = frozenset[str]


def label(depth: int, state: State) -> Label:
    def vector(votes: tuple[str, ...]) -> str:
        return "<<" + ", ".join(str((*VALUES, UNCERTAIN).index(v)) for v in votes) + ">>"

    return frozenset(
        (
            f"step = {depth}",
            f"estimates = {vector(state.estimate)}",
            f"decisions = {vector(state.decision)}",
            f"endorsements = {vector(state.endorsement)}",
            f"repeated = {str(state.repeated).upper()}",
        )
    )


def verify_graph(dot: str, setting: Setting) -> tuple[int, int]:
    expected: set[tuple[Label, Label]] = set()
    labels: set[Label] = set()
    frontier = {initial(setting)}
    for depth in range(31):
        following = set()
        for source in frontier:
            before = label(depth, source)
            require(before not in labels, "Step does not uniquely determine phase and turn")
            labels.add(before)
            for target in edges(setting, source).values():
                expected.add((before, label(depth + 1, target)))
                following.add(target)
        frontier = following
    require(not frontier and len(labels) == 359 and len(expected) == 456, "Schedule changed")

    nodes: dict[str, Label] = {}
    links = []
    for line in dot.splitlines():
        if match := re.match(r'(-?\d+) \[label="([^"]+)"', line):
            key, text = match.groups()
            entries = text.split(r"\n")
            prefix = "/\\\\ "
            require(
                key not in nodes
                and len(entries) == 5
                and all(item.startswith(prefix) for item in entries),
                "Invalid TLC node",
            )
            nodes[key] = frozenset(item.removeprefix(prefix) for item in entries)
        elif match := re.match(r"(-?\d+) -> (-?\d+) ", line):
            links.append(match.groups())
    require(len(nodes) == len(labels) and set(nodes.values()) == labels, "Wrong TLC states")
    require(
        len(links) == len(expected) and {(nodes[a], nodes[b]) for a, b in links} == expected,
        "Wrong TLC transitions",
    )
    return len(nodes), len(links)


def check_graph(
    java: Path, jar: Path, root: Path, module: Path, setting: Setting
) -> tuple[int, int]:
    directory = root / f"graph-{setting.decide}"
    directory.mkdir()
    shutil.copyfile(module, directory / module.name)
    config = directory / "graph.cfg"
    config.write_text(
        f"CONSTANT DecisionVotes = {setting.decide}\nINIT Init\nNEXT Next\nCHECK_DEADLOCK FALSE\n"
    )
    stdout = directory / "stdout"
    result = run_process(
        [
            java,
            "-Xmx384m",
            "-cp",
            jar,
            "tlc2.TLC",
            "-workers",
            "1",
            "-fp",
            "0",
            "-config",
            config.name,
            "-dump",
            "dot",
            "graph.dot",
            "-noGenerateSpecTE",
            module.stem,
        ],
        directory,
        stdout,
        directory / "stderr",
        60,
        768 * 1024,
    )
    require(
        result.exit_code == 0
        and result.limit is None
        and "457 states generated, 359 distinct states found, 0 states left on queue."
        in stdout.read_text(),
        "TLC did not exhaust the scheduled graph",
    )
    return verify_graph((directory / "graph.dot").read_text(), setting)

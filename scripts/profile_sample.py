#!/usr/bin/env python3
"""Convert macOS sample call-tree counts to self-weighted folded stacks.

Derived from actual /usr/bin/sample output, not from an Instruments schema.
Counts are periodic thread stack observations, NOT CPU nanoseconds. A parent's
inclusive count must cover its children; only the residual is attributed to
that parent's leaf, so inclusive counts never get counted twice.
"""

from __future__ import annotations

import re
import sys
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path

LINE = re.compile(r"^([ +|!:]*)(\d+)\s+(.*)$")


@dataclass
class Node:
    depth: int
    count: int
    name: str
    children: list[Node] = field(default_factory=list)


def collapse(text: str) -> Counter[str]:
    if "Call graph:\n" not in text:
        raise ValueError("sample output has no call graph")
    graph = text.split("Call graph:\n", 1)[1].split("Total number in stack", 1)[0]
    stack: list[Node] = []
    roots: list[Node] = []
    for line in graph.splitlines():
        match = LINE.match(line)
        if not match:
            continue
        prefix, count, frame = match.groups()
        name = frame.split("  (in ", 1)[0].strip().replace(";", ",")
        if "Thread_" in name:
            name = "thread"
        node = Node(len(prefix), int(count), name)
        while stack and stack[-1].depth >= node.depth:
            stack.pop()
        if stack:
            stack[-1].children.append(node)
        else:
            roots.append(node)
        stack.append(node)
    if not roots:
        raise ValueError("sample call graph contains no stack observations")
    folded: Counter[str] = Counter()

    def visit(node: Node, parents: list[str]) -> None:
        path = [*parents, node.name]
        child_count = sum(child.count for child in node.children)
        if child_count > node.count:
            raise ValueError(f"child counts exceed inclusive samples for {node.name}")
        residual = node.count - child_count
        if residual:
            folded[";".join(path)] += residual
        for child in node.children:
            visit(child, path)

    for node in roots:
        visit(node, [])
    if sum(folded.values()) != sum(node.count for node in roots):
        raise ValueError("folded sample count was not conserved")
    return folded


def main() -> int:
    if len(sys.argv) != 3:
        print("usage: profile_sample.py SAMPLE_TEXT FOLDED_OUTPUT", file=sys.stderr)
        return 2
    try:
        result = collapse(Path(sys.argv[1]).read_text())
        Path(sys.argv[2]).write_text(
            "".join(f"{path} {count}\n" for path, count in sorted(result.items()))
        )
    except (OSError, ValueError) as error:
        print(f"sample collapse failed: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Collapse exported Instruments CPU Profiler cycle weights without changing units."""

from __future__ import annotations

import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path


def collapse(path: Path) -> tuple[Counter[str], int]:
    """Resolve typed IDs in document order; each row contributes its cycles once."""
    root = ET.parse(path).getroot()
    definitions: dict[tuple[str, str], ET.Element] = {}
    for element in root.iter():
        if "id" in element.attrib:
            definitions[(element.tag, element.attrib["id"])] = element

    def resolve(element: ET.Element) -> ET.Element:
        if "ref" not in element.attrib:
            return element
        key = (element.tag, element.attrib["ref"])
        if key not in definitions:
            raise ValueError(f"unresolved Instruments reference {key}")
        return definitions[key]

    folded: Counter[str] = Counter()
    rows = 0
    for row in root.iter("row"):
        weights = [resolve(item) for item in row if item.tag == "cycle-weight"]
        stacks = [resolve(item) for item in row if item.tag == "tagged-backtrace"]
        if len(weights) != 1 or len(stacks) != 1:
            raise ValueError("CPU row requires one cycle-weight and tagged-backtrace")
        weight = int(weights[0].text or "0")
        if weight < 0:
            raise ValueError("negative CPU cycle weight")
        frames = []
        for item in stacks[0]:
            if item.tag != "frame":
                continue
            frame = resolve(item)
            name = frame.get("name") or frame.get("addr", "unknown")
            frames.append(name.replace(";", ":").replace("\n", " "))
        if frames and weight:
            folded[";".join(reversed(frames))] += weight
            rows += 1
    if not folded:
        raise ValueError("CPU Profiler export contains no weighted stacks")
    return folded, rows

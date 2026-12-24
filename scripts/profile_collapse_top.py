#!/usr/bin/env python3
# Copyright 2026 Asim Ihsan
#
# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# SPDX-License-Identifier: MPL-2.0

"""Summarize inferno folded stacks as a self-time-ranked function list.

Reads a folded-stack file (one `frame;frame;...;leaf <count>` line per collapsed
stack, as produced by `inferno-collapse-xctrace | rustfilt`) and prints, per leaf
function, its summed self-time sample count and percentage of the total, most
expensive first. Called by `scripts/profile_analyze.py`.

Usage: profile_collapse_top.py <folded-file>
"""

from __future__ import annotations

import sys
from collections import Counter


def summarize(folded_path: str) -> list[str]:
    self_time: Counter[str] = Counter()
    with open(folded_path, encoding="utf-8") as folded:
        for line in folded:
            line = line.rstrip("\n")
            if not line:
                continue
            # "<semicolon-separated frames> <count>". Rust frames contain spaces, so
            # split off the trailing count and keep the rest as the stack.
            stack, _, count = line.rpartition(" ")
            if not count.isdigit():
                continue
            leaf = stack.rpartition(";")[2]  # last frame = what was running
            self_time[leaf] += int(count)

    total = sum(self_time.values())
    if total == 0:
        return ["0\t0.0%\t(no samples captured)"]
    return [
        f"{count}\t{100 * count / total:.1f}%\t{leaf}" for leaf, count in self_time.most_common()
    ]


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: profile_collapse_top.py <folded-file>", file=sys.stderr)
        return 2
    print("\n".join(summarize(sys.argv[1])))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

# Adapted from constraint-solver for Model Workbench; file handling uses a context manager.

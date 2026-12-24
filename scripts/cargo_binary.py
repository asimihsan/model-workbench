#!/usr/bin/env python3
"""Locate Cargo binaries from build artifacts or the effective target directory."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def binary_path(profile: str, root: Path = ROOT) -> Path:
    result = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"],
        cwd=root,
        capture_output=True,
        text=True,
        check=True,
        timeout=60,
    )
    directory = Path(json.loads(result.stdout)["target_directory"])
    return directory / profile / "model-workbench-lab"


def build_artifact(lines: list[str]) -> Path:
    paths = set()
    for line in lines:
        record = json.loads(line)
        if (
            record.get("reason") == "compiler-artifact"
            and record.get("target", {}).get("name") == "model-workbench-lab"
            and record.get("executable")
        ):
            paths.add(record["executable"])
    if len(paths) != 1:
        raise ValueError("Cargo build must produce exactly one lab executable artifact")
    return Path(paths.pop()).resolve()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--from-build", action="store_true")
    parser.add_argument("--profile", default="profiling")
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args()
    path = (
        build_artifact(sys.stdin.read().splitlines())
        if args.from_build
        else binary_path(args.profile, args.root)
    )
    print(path)


if __name__ == "__main__":
    main()

"""Create a proof-control mutation only when its production anchor is unique."""

import argparse
from pathlib import Path


def mutate(source_path: Path, mutant_path: Path, original: str, replacement: str) -> None:
    source = source_path.read_text()
    if source.count(original) != 1:
        raise ValueError("expected exactly one production branch to mutate")
    mutant_path.write_text(source.replace(original, replacement))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("mutant", type=Path)
    parser.add_argument("original")
    parser.add_argument("replacement")
    args = parser.parse_args()
    try:
        mutate(args.source, args.mutant, args.original, args.replacement)
    except ValueError as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()

"""List maintained files that meet the design-review threshold."""

import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REVIEW_LINES = 500
SOURCE_SUFFIXES = {
    ".als",
    ".cjs",
    ".css",
    ".grammar",
    ".html",
    ".js",
    ".mjs",
    ".model",
    ".py",
    ".qnt",
    ".rs",
    ".sh",
    ".sheep",
    ".toml",
    ".yaml",
    ".yml",
}


def maintained(path: Path) -> bool:
    if (
        path.parts[0] == "licenses"
        or path.parts[:2] == (".mise", "locks")
        or any(part in {"generated", "node_modules", "target", "vendor"} for part in path.parts)
    ):
        return False
    return (
        path.suffix in SOURCE_SUFFIXES
        or path.parts[0] == "mise-tasks"
        or (path.parts[0] == "scripts" and not path.suffix)
    )


def report(root: Path, paths: list[str]) -> None:
    tracked_and_new = subprocess.check_output(
        [
            "git",
            "--literal-pathspecs",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            *paths,
        ],
        cwd=root,
    )
    for name in sorted(set(tracked_and_new.split(b"\0")) - {b""}):
        relative = Path(os.fsdecode(name))
        path = root / relative
        if (
            not maintained(relative)
            or path.is_symlink()
            or not path.is_file()
            or not path.resolve().is_relative_to(root)
        ):
            continue
        content = path.read_bytes()
        lines = content.count(b"\n") + int(bool(content) and not content.endswith(b"\n"))
        if lines >= REVIEW_LINES:
            print(f"{lines}\t{json.dumps(relative.as_posix())}")


if __name__ == "__main__":
    report(ROOT, sys.argv[1:])

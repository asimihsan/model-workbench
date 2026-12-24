"""Render and bind the teaching diagrams to their SheepText sources.

The checked SVGs make ordinary documentation builds independent of SheepText.
Pass --binary to use a particular local SheepText checkout without rebuilding it.
"""

import argparse
import hashlib
import json
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCES = ROOT / "site/diagrams"
OUTPUT = ROOT / "site/docs/_static"


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check() -> None:
    manifest = json.loads((SOURCES / "manifest.json").read_text())
    for diagram in manifest["diagrams"]:
        for kind in ("source", "svg"):
            path = (ROOT / diagram[kind]).resolve()
            if not path.is_relative_to(ROOT) or digest(path) != diagram[kind + "_sha256"]:
                raise ValueError(f"Diagram {kind} changed: {diagram[kind]}; regenerate diagrams")


def render(binary: Path) -> None:
    binary = binary.resolve()
    version = subprocess.check_output([str(binary), "--version"], text=True, timeout=10).strip()
    diagrams = []
    for source in sorted(SOURCES.glob("*.sheep")):
        destination = OUTPUT / (source.stem + ".svg")
        subprocess.run(
            [str(binary), "render", str(source), "--format", "svg", "--out", str(destination)],
            check=True,
            timeout=45,
        )
        diagrams.append(
            {
                "source": str(source.relative_to(ROOT)),
                "source_sha256": digest(source),
                "svg": str(destination.relative_to(ROOT)),
                "svg_sha256": digest(destination),
            }
        )
    (SOURCES / "manifest.json").write_text(
        json.dumps(
            {
                "schema_version": 1,
                "renderer": version,
                "renderer_sha256": digest(binary),
                "meaning": "Illustrative model executions; native tutorial receipts remain executable evidence",
                "diagrams": diagrams,
            },
            indent=2,
        )
        + "\n"
    )
    check()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if args.check:
        check()
    else:
        executable = args.binary or shutil.which("sheeptext")
        if not executable:
            parser.error("SheepText not found; pass --binary PATH")
        render(Path(executable))


if __name__ == "__main__":
    main()

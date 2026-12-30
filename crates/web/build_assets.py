"""Stage checked example sources and a revision-bound browser build identity."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import TypedDict


class SourceEntry(TypedDict):
    source: str


class SourceCatalog(TypedDict):
    version: int
    examples: list[SourceEntry]


def stage_assets(stage: Path) -> None:
    root = Path(__file__).resolve().parents[2]
    catalog: SourceCatalog = json.loads((root / "examples/catalog.json").read_text())
    if catalog["version"] != 1:
        raise SystemExit("unsupported example catalog")
    (stage / "examples").mkdir()
    subprocess.run(
        [sys.executable, "-B", root / "scripts/retry_workers.py", stage / "examples"], check=True
    )
    shutil.copyfile(root / "examples/catalog.json", stage / "examples/catalog.json")
    for entry in catalog["examples"]:
        source = Path(entry["source"])
        if source.is_absolute() or ".." in source.parts or source.parts[0] != "examples":
            raise SystemExit("example source escaped the checked examples directory")
        destination = stage / source
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root / source, destination)
    revision = (
        os.environ.get("WORKBENCH_BUILD_REVISION")
        or subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
    )
    dirty = bool(
        subprocess.check_output(["git", "status", "--porcelain"], cwd=root, text=True).strip()
    )
    shutil.copyfile(root / "crates/web/guide.md", stage / "index.md")
    mermaid = root / "crates/web/bridge/node_modules/mermaid"
    shutil.copyfile(mermaid / "dist/mermaid.min.js", stage / "mermaid.min.js")
    shutil.copyfile(mermaid / "LICENSE", stage / "notices/mermaid.txt")
    for asset in ("webmcp.js", "tool-worker.js", "tool-evidence.js", "diagram.js", "mermaid-frame.js"):
        shutil.copyfile(root / "crates/web/public" / asset, stage / asset)
    artifacts = {
        str(p.relative_to(stage)): hashlib.sha256(p.read_bytes()).hexdigest()
        for p in sorted(stage.rglob("*"))
        if p.is_file()
    }
    (stage / "build.json").write_text(
        json.dumps(
            {
                "schema_version": 1,
                "revision": revision,
                "working_copy_dirty": dirty,
                "engine": "model-workbench-wasm",
                "ui": "model-workbench-web",
                "artifacts_sha256": artifacts,
            },
            indent=2,
        )
        + "\n"
    )


if __name__ == "__main__":
    stage_assets(Path(sys.argv[1]))

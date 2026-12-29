"""Execute published tutorial cases against a freshly built native CLI."""

import argparse
import hashlib
import json
import shutil
import subprocess
import tempfile
from pathlib import Path
from typing import TypedDict

from tutorial_cases import CASES


class StepResult(TypedDict):
    tutorial: str
    step: str
    exit_code: int
    expected_verdict: str


ROOT = Path(__file__).resolve().parents[1]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/model-workbench")
    parser.add_argument("--out", type=Path, default=ROOT / "target/site-evidence/tutorial.json")
    args = parser.parse_args()
    binary = args.binary.resolve()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    results: list[StepResult] = []
    artifacts: dict[str, str] = {}
    for name, steps in CASES.items():
        with tempfile.TemporaryDirectory(prefix=f"workbench-{name}-") as directory:
            for step in steps:
                command = [str(binary), *(arg.format(artifacts=directory) for arg in step.args)]
                result = subprocess.run(
                    command, cwd=ROOT, capture_output=True, text=True, timeout=30, check=False
                )
                markers = step.stdout_markers or (f"verdict={step.verdict} ",)
                if result.returncode != step.exit_code or any(
                    marker not in result.stdout for marker in markers
                ):
                    raise RuntimeError(
                        f"{name}: {step.title}: exit={result.returncode}\n{result.stdout}\n{result.stderr}"
                    )
                if "--mermaid" in step.args:
                    path = Path(command[command.index("--mermaid") + 1])
                    if not path.is_file() or "sequenceDiagram" not in path.read_text().splitlines():
                        raise RuntimeError(
                            f"{name}: {step.title}: missing Mermaid sequence diagram"
                        )
                results.append(
                    {
                        "tutorial": name,
                        "step": step.title,
                        "exit_code": result.returncode,
                        "expected_verdict": step.verdict,
                    }
                )
            for source in sorted(Path(directory).iterdir()):
                if not source.is_file() or source.suffix not in {".json", ".mmd", ".model"}:
                    continue
                destination = args.out.parent / "tutorial-artifacts" / name / source.name
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source, destination)
                artifacts[str(destination.relative_to(args.out.parent))] = hashlib.sha256(
                    source.read_bytes()
                ).hexdigest()
    args.out.write_text(
        json.dumps(
            {
                "status": "passed",
                "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
                "steps": results,
                "artifacts_sha256": artifacts,
            },
            indent=2,
        )
        + "\n"
    )
    print(f"{len(results)} tutorial steps passed: {args.out}")


if __name__ == "__main__":
    main()

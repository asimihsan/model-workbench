"""Bind a completed Order Delivery design review to its input and executable."""

import argparse
import hashlib
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

SOURCE = "order_delivery.model"
ENGINE = "workbench-cli.txt"
FILES = (
    SOURCE,
    "revision.txt",
    ENGINE,
    "queued.trace.json",
    "queued.mmd",
    "contrast.txt",
    "scheduled/01-baseline.trace.json",
    "scheduled/02-alternative.trace.json",
    "forgotten.mmd",
    "never-forget.txt",
)


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cli_identity(command: str) -> str:
    path = shutil.which(command)
    if path is None:
        raise ValueError("Cannot find the Workbench executable")
    executable = Path(path).resolve(strict=True)
    checksum = digest(executable)
    version = subprocess.check_output([executable, "--version"], text=True, timeout=10).strip()
    if not version or "\n" in version:
        raise ValueError("Expected one Workbench version line")
    return f"{version}\nExecutable SHA-256 {checksum}"


def check_trace(path: Path, source: str, scenario: str) -> None:
    payload = json.loads(path.read_bytes())["payload"]
    if (
        payload["source_sha256"],
        payload["model"],
        payload["scenario"],
        payload["property"],
    ) != (source, "OrderDelivery", scenario, "DeliveredAfterAcceptance"):
        raise ValueError(f"Trace selection or source differs for {path.name}")


def seal(directory: Path, command: str, identity: str) -> None:
    if cli_identity(command) != identity:
        raise ValueError("Workbench executable changed during the design review")
    source = digest(directory / SOURCE)
    check_trace(directory / "queued.trace.json", source, "BestEffort")
    check_trace(directory / "scheduled/02-alternative.trace.json", source, "ScheduledRetry")
    digests = {name: digest(directory / name) for name in FILES if name != ENGINE}
    report = (directory / "contrast.txt").read_text(encoding="utf-8").splitlines()
    for side, name in (
        ("baseline", "01-baseline.trace.json"),
        ("alternative", "02-alternative.trace.json"),
    ):
        checksum = digests[f"scheduled/{name}"]
        if f"{side} publication=saved name={name} sha256={checksum}" not in report:
            raise ValueError(f"Contrast receipt differs for {name}")
    if digests["queued.trace.json"] != digests["scheduled/01-baseline.trace.json"]:
        raise ValueError("Queued trace differs from the saved baseline")
    with (directory / ENGINE).open("x", encoding="utf-8") as output:
        output.write(identity + "\n")
    digests[ENGINE] = digest(directory / ENGINE)
    checksums = "".join(f"{digests[name]}  {name}\n" for name in FILES)
    with tempfile.TemporaryDirectory(dir=directory) as staging:
        manifest = Path(staging) / "SHA256SUMS"
        manifest.write_text(checksums, encoding="utf-8")
        manifest.replace(directory / manifest.name)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="operation", required=True)
    identify = commands.add_parser("identify")
    identify.add_argument("cli")
    complete = commands.add_parser("seal")
    complete.add_argument("directory", type=Path)
    complete.add_argument("cli")
    complete.add_argument("identity")
    args = parser.parse_args()
    if args.operation == "identify":
        print(cli_identity(args.cli))
    else:
        seal(args.directory, args.cli, args.identity)


if __name__ == "__main__":
    main()

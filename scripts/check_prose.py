"""Run Vale over maintained documentation and prevent its baseline from growing."""

import argparse
import json
import subprocess
import sys
from collections import Counter
from dataclasses import asdict, dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BASELINE = ".vale/baseline.json"
THIRD_PARTY = ("licenses/", "examples/two-phase-commit/notices/")


@dataclass(frozen=True)
class Alert:
    rule: str
    line: int
    message: str
    severity: str
    start: int
    end: int


@dataclass(frozen=True, order=True)
class Fingerprint:
    path: str
    rule: str
    severity: str
    message: str
    source: str


@dataclass(frozen=True)
class Finding:
    key: Fingerprint
    line: int
    start: int
    end: int


def documents() -> list[str]:
    raw = subprocess.check_output(
        [
            "git",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            "*.md",
            "*.rst",
        ],
        cwd=ROOT,
    )
    paths = {path.decode("utf-8") for path in raw.split(b"\0") if path}
    return [
        path
        for path in sorted(paths)
        if not path.startswith(THIRD_PARTY)
        and (ROOT / path).is_file()
        and (ROOT / path).resolve().is_relative_to(ROOT)
    ]


def lint(paths: list[str]) -> dict[str, list[Alert]]:
    result = subprocess.check_output(
        [
            "vale",
            "--config=.vale.ini",
            "--no-global",
            "--no-skip",
            "--no-exit",
            "--output=JSON",
            "--",
            *paths,
        ],
        cwd=ROOT,
    )
    decoded: object = json.loads(result)
    if not isinstance(decoded, dict):
        raise TypeError("Vale returned a non-object report")
    findings: dict[str, list[Alert]] = {}
    for path, values in decoded.items():
        if not isinstance(path, str) or not isinstance(values, list):
            raise TypeError("Vale returned an invalid report entry")
        alerts: list[Alert] = []
        for value in values:
            if not isinstance(value, dict):
                raise TypeError("Vale returned a non-object alert")
            check, line, message, severity, span = (
                value.get(field) for field in ("Check", "Line", "Message", "Severity", "Span")
            )
            if (
                not isinstance(check, str)
                or type(line) is not int
                or not isinstance(message, str)
                or not isinstance(severity, str)
                or not isinstance(span, list)
                or len(span) != 2
            ):
                raise ValueError("Vale returned an invalid alert")
            start, end = span
            if type(start) is not int or type(end) is not int:
                raise ValueError("Vale returned an invalid span")
            alerts.append(Alert(check, line, message, severity, start, end))
        findings[path] = alerts
    return findings


def locate(path: str, lines: list[str], alerts: list[Alert]) -> list[Finding]:
    findings = []
    for alert in sorted(alerts, key=lambda item: (item.line, item.start, item.end, item.rule)):
        line = alert.line
        if not 1 <= line <= len(lines):
            raise ValueError(f"{path}: Vale reported an invalid line {line}")
        key = Fingerprint(
            path,
            alert.rule,
            alert.severity,
            alert.message,
            " ".join(lines[line - 1].split()),
        )
        findings.append(Finding(key, line, alert.start, alert.end))
    return findings


def read_baseline(content: str) -> Counter[Fingerprint]:
    return Counter(Fingerprint(**row) for row in json.loads(content))


def serialize_baseline(baseline: Counter[Fingerprint]) -> str:
    return (
        json.dumps(
            [asdict(key) for key in sorted(baseline.elements())], indent=2, ensure_ascii=False
        )
        + "\n"
    )


def committed_baseline(ref: str) -> Counter[Fingerprint] | None:
    revision = subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", f"{ref}^{{commit}}"],
        cwd=ROOT,
        text=True,
    ).strip()
    paths = subprocess.check_output(
        ["git", "ls-tree", "--name-only", revision, "--", BASELINE], cwd=ROOT, text=True
    )
    if not paths:
        # The commit that installs Vale is the start of the baseline.
        return None
    return read_baseline(
        subprocess.check_output(["git", "show", f"{revision}:{BASELINE}"], cwd=ROOT, text=True)
    )


def compare(
    findings: list[Finding], baseline: Counter[Fingerprint]
) -> tuple[list[tuple[Finding, bool]], Counter[Fingerprint]]:
    remaining = baseline.copy()
    classified = []
    for finding in findings:
        known = remaining[finding.key] > 0
        if known:
            remaining[finding.key] -= 1
        classified.append((finding, known))
    return classified, +remaining


def print_key(label: str, key: Fingerprint, count: int) -> None:
    print(f"{label} ({count}) {key.path}: {key.severity} [{key.rule}] {key.message}")
    print(f"  {key.source}")


def check(inventory: bool, prune: bool, baseline_ref: str) -> int:
    paths = documents()
    if not paths:
        raise ValueError("No maintained documentation found.")

    baseline_file = ROOT / BASELINE
    baseline = read_baseline(baseline_file.read_text(encoding="utf-8"))
    previous = committed_baseline(baseline_ref)
    growth = baseline - previous if previous is not None else Counter()

    findings = [
        finding
        for path, alerts in sorted(lint(paths).items())
        if alerts
        for finding in locate(path, (ROOT / path).read_text(encoding="utf-8").splitlines(), alerts)
    ]
    classified, stale = compare(findings, baseline)

    for finding, known in classified:
        if inventory or not known:
            key = finding.key
            label = "tracked" if known else "new"
            print(
                f"{key.path}:{finding.line}:{finding.start}-{finding.end}: "
                f"{label} {key.severity} [{key.rule}] {key.message}"
            )
    for key, count in sorted(growth.items()):
        print_key("Baseline addition", key, count)
    for key, count in sorted(stale.items()):
        print_key("Resolved baseline finding", key, count)

    stale_count = stale.total()
    if stale and prune and not growth:
        baseline_file.write_text(serialize_baseline(baseline - stale), encoding="utf-8")
        print(f"Removed {stale_count} from the baseline at {BASELINE}.")
        stale_count = 0
    elif stale:
        print("Run mise run site:lint -- --prune to remove resolved baseline findings.")

    new_count = sum(not known for _finding, known in classified)
    print(
        f"Checked {len(paths)} documentation files. {len(findings)} Vale findings "
        f"({len(findings) - new_count} tracked, {new_count} new)."
    )
    return int(bool(new_count or stale_count or growth))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--inventory", action="store_true", help="Show every finding")
    modes.add_argument("--prune", action="store_true", help="Remove resolved baseline findings")
    parser.add_argument("--baseline-ref", default="HEAD", help="Compare baseline to this revision")
    args = parser.parse_args()

    try:
        return check(args.inventory, args.prune, args.baseline_ref)
    except (OSError, ValueError, TypeError, subprocess.CalledProcessError) as error:
        print(f"Vale check failed: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())

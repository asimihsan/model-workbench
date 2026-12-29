"""Compare equivalent quorum guards using one revision-stamped native engine."""

import argparse
import json
import re
import subprocess
from dataclasses import asdict
from pathlib import Path
from statistics import median
from typing import Any

from benchmark import Trial, inventory, read_report, sample, sha
from check_one_round import require

ARMS = ("legacy", "cardinality")
GUARDS = (
    ("any p in support: not atMostOne({q in support | q != p})", "2 < cardinality(support)"),
    ("not atLeastThree({p in Replica | not (p in support)})", "3 < cardinality(support)"),
)


def use_cardinality(source: str) -> str:
    for previous, replacement in GUARDS:
        require(source.count(previous) == 1, f"Expected one original guard: {previous}")
        source = source.replace(previous, replacement)
    return source


def compare_pair(
    roots: dict[str, Path], case: Trial, index: int, pair: dict[str, dict[str, Any]]
) -> None:
    legacy, counted = (pair[arm]["stats"] for arm in ARMS)
    counters = ("admissible_instances", "candidates_started", "states", "named_edges")
    require(
        all(legacy[key] == counted[key] for key in counters),
        f"Search changed when counting votes in {case.name}, trial {index}",
    )
    if case.verdict == "violation":
        payloads = []
        for arm in ARMS:
            payload = read_report(roots[arm] / f"{index:02}-{case.name}" / "witness.json")[
                "payload"
            ]
            del payload["source_sha256"]
            payloads.append(payload)
        require(payloads[0] == payloads[1], f"Concrete witness changed in {case.name}")


def summarize(runs: list[dict[str, Any]], cases: tuple[Trial, ...]) -> dict[str, Any]:
    summary = {}
    for case in cases:
        by_arm = {}
        for arm in ARMS:
            chosen = [row for row in runs if row["case"] == case.name and row["arm"] == arm]
            work = {int(row["stats"]["work"]) for row in chosen}
            require(len(work) == 1, f"Logical work changed across repetitions: {case.name}/{arm}")
            by_arm[arm] = {
                "median_wall_seconds": median(row["check"]["wall_seconds"] for row in chosen),
                "median_cpu_seconds": median(
                    row["check"]["user_seconds"] + row["check"]["system_seconds"] for row in chosen
                ),
                "maximum_peak_rss_kib": max(row["check"]["peak_rss_kib"] for row in chosen),
                "work": next(iter(work)),
            }
        summary[case.name] = by_arm
    return summary


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("revision")
    parser.add_argument("output", type=Path)
    parser.add_argument("--trials", type=int, default=6)
    args = parser.parse_args()
    require(
        re.fullmatch(r"[a-f0-9]{40}", args.revision) is not None, "Expected exact engine revision"
    )
    require(
        2 <= args.trials <= 30 and args.trials % 2 == 0, "Specify an even trial count from 2 to 30"
    )
    cli = args.cli.resolve(strict=True)
    binary_sha = sha(cli)
    version = subprocess.check_output([cli, "--version"], text=True, timeout=10).strip()
    require(version.endswith(f"(revision {args.revision})"), "Expected revision-stamped CLI")

    cases = inventory()
    output = args.output.resolve()
    output.mkdir()
    roots = {arm: output / arm for arm in ARMS}
    for directory in roots.values():
        directory.mkdir()
    for file in sorted({case.file for case in cases}):
        source = Path(__file__).with_name(file).read_text()
        (roots["legacy"] / file).write_text(source)
        (roots["cardinality"] / file).write_text(use_cardinality(source))

    runs = []
    for index in range(args.trials):
        ordered = cases if index % 2 == 0 else tuple(reversed(cases))
        for position, case in enumerate(ordered):
            order = ARMS if (index + position) % 2 == 0 else ARMS[::-1]
            pair = {}
            for arm in order:
                result = sample(cli, roots[arm], case, index, args.revision)
                runs.append({"arm": arm, **result})
                pair[arm] = result
            compare_pair(roots, case, index, pair)
    require(sha(cli) == binary_sha, "Benchmark CLI changed during the campaign")
    report = {
        "revision": args.revision,
        "version": version,
        "binary_sha256": binary_sha,
        "trial_count": args.trials,
        "cases": [asdict(case) for case in cases],
        "runs": runs,
        "summary": summarize(runs, cases),
    }
    (output / "cardinality.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()

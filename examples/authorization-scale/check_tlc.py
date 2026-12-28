# SPDX-License-Identifier: MPL-2.0
"""Run the authorization model with the pinned TLC release."""

import argparse
import hashlib
import json
import re
import shutil
import signal
import sys
from dataclasses import asdict, dataclass
from pathlib import Path
from tempfile import TemporaryDirectory

from generate import Scope, named_scopes
from measure_process import run_process
from repaired_counts import repaired_counts

TLC_SHA256 = "660e7b331afbf57249801377f8352d12d953c838bf94e1dedd6b4c42bc6766c8"
MODEL = Path(__file__).with_name("tla") / "WorkspaceAccess.tla"
COUNTS = re.compile(
    r"(\d+) states generated, (\d+) distinct states found, (\d+) states left on queue\."
)
PROGRESS = re.compile(
    r"([\d,]+) states generated(?: \([^)]*\))?, "
    r"([\d,]+) distinct states found(?: \([^)]*\))?, ([\d,]+) states left on queue"
)


@dataclass(frozen=True)
class Policy:
    access: str = "local"
    self_grant: bool = False
    trust_revoked: bool = False
    ordinary_grant: bool = True
    delegate: bool = False
    review: bool = False


POLICIES = {
    "Repaired": Policy(),
    "SelfService": Policy(self_grant=True),
    "RevokedAcceptance": Policy(trust_revoked=True),
    "StaleGrant": Policy(access="stored"),
    "CrossWorkspace": Policy(access="any"),
    "DelegateOnly": Policy(delegate=True),
    "ReviewOnly": Policy(review=True),
    "JointPromotion": Policy(delegate=True, review=True),
    "DenyAll": Policy(ordinary_grant=False),
    "SelfAndStale": Policy(access="stored", self_grant=True),
    "FixedSelfButStale": Policy(access="stored"),
}


@dataclass(frozen=True)
class Query:
    policy: str
    invariant: str
    tiny_depth: int | None = None


QUERIES = (
    Query("Repaired", "AuthorizationSafe"),
    Query("SelfService", "NoUnexpectedAdmin", 1),
    Query("RevokedAcceptance", "NoRevokedAcceptance", 3),
    Query("StaleGrant", "AccessIsLocal", 4),
    Query("CrossWorkspace", "AccessIsLocal"),
    Query("DelegateOnly", "NoUnexpectedAdmin"),
    Query("ReviewOnly", "NoUnexpectedAdmin"),
    Query("JointPromotion", "NoUnexpectedAdmin", 5),
    Query("Repaired", "NoIntendedGrant", 3),
    Query("DenyAll", "AuthorizationSafe"),
    Query("DenyAll", "NoIntendedGrant"),
    Query("SelfAndStale", "NoUnexpectedAdmin", 1),
    Query("SelfAndStale", "NoStaleViewerAfterRemoval", 4),
    Query("FixedSelfButStale", "NoStaleViewerAfterRemoval", 4),
    Query("Repaired", "NoStaleViewerAfterRemoval"),
    Query("FixedSelfButStale", "NoUnexpectedAdmin"),
    Query("FixedSelfButStale", "AccessIsLocal", 4),
)


def constant_bindings(scope: Scope, query: Query) -> dict[str, int | str | bool]:
    policy = POLICIES[query.policy]
    return {
        "UserCount": scope.users,
        "WorkspaceCount": scope.workspaces,
        "HomeWorkspaceCount": scope.home_workspace_count,
        "ChannelCount": scope.channels,
        "RoleCount": scope.roles,
        "AccessPolicy": policy.access,
        "SelfGrant": policy.self_grant,
        "TrustRevoked": policy.trust_revoked,
        "OrdinaryGrant": policy.ordinary_grant,
        "DelegatePromotion": policy.delegate,
        "ReviewPromotion": policy.review,
    }


def configuration(scope: Scope, query: Query) -> str:
    values = constant_bindings(scope, query)
    return "\n".join(
        (
            "INIT Init",
            "NEXT Next",
            "CHECK_DEADLOCK FALSE",
            f"INVARIANT {query.invariant}",
            "CONSTANTS",
            *(
                f"{name} = {json.dumps(value) if isinstance(value, str) else str(value).upper()}"
                for name, value in values.items()
            ),
            "",
        )
    )


def run(
    java: Path,
    jar: Path,
    output: Path,
    scope: Scope,
    query: Query,
    limit: int,
    heap: int,
    rss_kib: int | None = None,
) -> dict[str, object]:
    directory = output / f"{query.policy}-{query.invariant}"
    directory.mkdir()
    shutil.copyfile(MODEL, directory / MODEL.name)
    (directory / MODEL.with_suffix(".cfg").name).write_text(configuration(scope, query))
    command = [
        str(java),
        "-XX:+UseParallelGC",
        f"-Xmx{heap}m",
        "-cp",
        str(jar),
        "tlc2.TLC",
        "-workers",
        "1",
        "-fp",
        "0",
        "-seed",
        "1",
        "-noGenerateSpecTE",
    ]
    output_log, error_log = directory / "tlc.log", directory / "tlc.stderr"
    with TemporaryDirectory(dir=directory, prefix="tlc-state-") as state_dir:
        measured = run_process(
            [*command, "-metadir", str(Path(state_dir).resolve()), MODEL.name],
            directory,
            output_log,
            error_log,
            limit,
            rss_kib,
        )
    exit_code = measured.exit_code
    content = output_log.read_text()
    counts = list(COUNTS.finditer(content))
    generations, states, remaining = map(int, counts[-1].groups()) if counts else (None,) * 3
    progress = list(PROGRESS.finditer(content))
    last_observed = None
    if not counts and progress:
        observed = [int(count.replace(",", "")) for count in progress[-1].groups()]
        last_observed = dict(
            zip(
                ("states_generated", "distinct_states", "queued_states"),
                observed,
                strict=True,
            )
        )
    steps: int | None = None
    if measured.limit is not None:
        outcome = measured.limit
    elif exit_code == -signal.SIGKILL:
        outcome = "killed"
    elif exit_code and "java.lang.OutOfMemoryError" in content + error_log.read_text():
        outcome = "memory_cutoff"
    elif exit_code == 0 and "Model checking completed. No error has been found." in content:
        if remaining != 0 or states is None or generations is None:
            raise ValueError(f"TLC did not report exhaustion in {directory}")
        outcome = "holds"
    elif exit_code == 12 and f"Invariant {query.invariant} is violated." in content:
        outcome = "violation"
        trace_states = re.findall(r"^State (\d+):", content, re.MULTILINE)
        if not trace_states:
            raise ValueError(f"TLC reported a violation without a trace in {directory}")
        steps = int(trace_states[-1]) - 1
    else:
        raise ValueError(f"TLC did not complete a verification in {directory} (exit {exit_code})")
    if query == QUERIES[0] and outcome == "holds":
        expected_states, expected_edges = repaired_counts(scope)
        if (states, generations) != (expected_states, expected_edges + 1):
            raise ValueError(
                f"TLC disagrees with the independent repaired graph count in {directory}"
            )
    return {
        "policy": query.policy,
        "invariant": query.invariant,
        "outcome": outcome,
        "states_generated": generations,
        "distinct_states": states,
        "queued_states": remaining,
        "witness_steps": steps,
        "last_observed": last_observed,
        **asdict(measured),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    scopes = named_scopes()
    parser.add_argument("--scope", choices=scopes, default="tiny")
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--seconds", type=int, default=15)
    parser.add_argument("--heap-mib", type=int, default=256)
    parser.add_argument("--safety-only", action="store_true")
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("the measurement harness requires Linux resource accounting")
    if args.seconds <= 0 or args.heap_mib <= 0:
        parser.error("limits must be positive")
    scope = scopes[args.scope]
    with args.jar.open("rb") as jar_stream:
        if hashlib.file_digest(jar_stream, "sha256").hexdigest() != TLC_SHA256:
            parser.error("TLC jar checksum does not match")
    args.output.mkdir()
    receipt = {
        "scope": scope.record(),
        "jar_sha256": TLC_SHA256,
        "source_sha256": hashlib.sha256(MODEL.read_bytes()).hexdigest(),
        "wall_limit_seconds": args.seconds,
        "heap_limit_mib": args.heap_mib,
    }
    with (args.output / "screen.jsonl").open("w") as results:
        for query in QUERIES[:1] if args.safety_only else QUERIES:
            row = run(
                args.java.resolve(),
                args.jar.resolve(),
                args.output.resolve(),
                scope,
                query,
                args.seconds,
                args.heap_mib,
            )
            print(json.dumps(receipt | row), file=results, flush=True)
            expected_depth = query.tiny_depth
            if query.policy == "CrossWorkspace" and scope.workspaces > 1:
                expected_depth = 3
            expected = "holds" if expected_depth is None else "violation"
            definitive = row["outcome"] in {"holds", "violation"}
            if (definitive or args.scope == "tiny") and (
                row["outcome"] != expected or row["witness_steps"] != expected_depth
            ):
                raise ValueError(f"Unexpected result for {query.policy}/{query.invariant}: {row}")


if __name__ == "__main__":
    main()

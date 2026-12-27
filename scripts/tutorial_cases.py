"""One source of executable tutorial commands for documentation and validation."""

import shlex
from dataclasses import dataclass


@dataclass(frozen=True)
class Step:
    title: str
    args: tuple[str, ...]
    exit_code: int
    verdict: str


STARTUP = "examples/startup/startup.model"
FENCING = "examples/fencing/fencing.model"
TWO_PHASE_COMMIT = "examples/two-phase-commit/two_phase_commit.model"
WORKSHOP_CLAIMS = "examples/workshop-claims/workshop_claims.model"
DURABLE_INBOX = "examples/durable-inbox/durable_inbox.model"


def check(model: str, scenario: str, prop: str, *extra: str) -> tuple[str, ...]:
    return ("check", model, "--scenario", scenario, "--property", prop, *extra)


def recorded(
    model: str,
    scenario: str,
    prop: str,
    stem: str,
    *,
    broken: bool = False,
    exit_code: int | None = None,
) -> tuple[Step, Step]:
    """Keep each teaching witness and its replay adjacent and independently named."""
    trace = "{artifacts}/" + stem + ".json"
    return (
        Step(
            f"{'Expose' if broken else 'Find'} {scenario}/{prop}",
            check(model, scenario, prop, "--trace", trace),
            int(broken) if exit_code is None else exit_code,
            "violation" if broken else "found",
        ),
        Step(f"Replay {scenario}/{prop}", ("replay", model, trace), 0, "valid-replay"),
    )


CASES: dict[str, tuple[Step, ...]] = {
    "two-phase-commit": (
        Step(
            "Check participant consistency",
            check(TWO_PHASE_COMMIT, "Safe", "Consistent"),
            0,
            "holds",
        ),
        *recorded(TWO_PHASE_COMMIT, "Broken", "Consistent", "2pc-timeout", broken=True),
        *recorded(TWO_PHASE_COMMIT, "Safe", "AllCommitted", "2pc-committed"),
    ),
    "workshop-claims": (
        Step(
            "Check single-use admission",
            check(WORKSHOP_CLAIMS, "SafeDesk", "OneVisitPerClaim"),
            0,
            "holds",
        ),
        *recorded(
            WORKSHOP_CLAIMS,
            "ReusableClaim",
            "OneVisitPerClaim",
            "claim-reuse",
            broken=True,
            exit_code=0,
        ),
        *recorded(
            WORKSHOP_CLAIMS,
            "UncheckedSession",
            "NoOldAdmission",
            "claim-session",
            broken=True,
            exit_code=0,
        ),
        *recorded(
            WORKSHOP_CLAIMS, "SafeDesk", "OldClaimsClear", "claim-stalled", broken=True, exit_code=0
        ),
        Step(
            "Require eventual clearance",
            check(WORKSHOP_CLAIMS, "ScheduledCleanup", "OldClaimsClear"),
            0,
            "holds",
        ),
        *recorded(WORKSHOP_CLAIMS, "SafeDesk", "BothAdmitted", "claim-admissions"),
        *recorded(WORKSHOP_CLAIMS, "ScheduledCleanup", "BothOldClaimsCleared", "claim-clearances"),
    ),
    "durable-inbox": (
        Step(
            "Check at-most-once application", check(DURABLE_INBOX, "Safe", "AtMostOnce"), 0, "holds"
        ),
        Step(
            "Check acknowledged effects survive",
            check(DURABLE_INBOX, "Safe", "AckedEffect"),
            0,
            "holds",
        ),
        *recorded(DURABLE_INBOX, "Split", "AtMostOnce", "inbox-split", broken=True),
        *recorded(DURABLE_INBOX, "Forgotten", "AtMostOnce", "inbox-forgotten", broken=True),
        *recorded(DURABLE_INBOX, "LostEffect", "AckedEffect", "inbox-lost-effect", broken=True),
        *recorded(DURABLE_INBOX, "Safe", "CrashBeforeAck", "inbox-before-ack"),
        *recorded(DURABLE_INBOX, "Safe", "RecoveredBoth", "inbox-recovered"),
    ),
    "startup": (
        Step(
            "Generate a nonempty graph",
            check(
                STARTUP,
                "Fair",
                "HasDependency",
                "--instance-out",
                "{artifacts}/startup.instance.json",
            ),
            0,
            "instance-found",
        ),
        Step(
            "Check guarded safety on the saved graph",
            check(
                STARTUP,
                "Fair",
                "RunningDependencies",
                "--instance",
                "{artifacts}/startup.instance.json",
            ),
            0,
            "holds",
        ),
        Step(
            "Check fair completion",
            check(
                STARTUP,
                "Fair",
                "EventuallyStarted",
                "--instance",
                "{artifacts}/startup.instance.json",
            ),
            0,
            "holds",
        ),
        Step(
            "Find the unsafe policy failure",
            check(
                STARTUP,
                "Fair",
                "UnsafeRunningDependencies",
                "--instance",
                "{artifacts}/startup.instance.json",
                "--trace",
                "{artifacts}/startup-unsafe.json",
            ),
            1,
            "violation",
        ),
        Step(
            "Replay the finite witness",
            ("replay", STARTUP, "{artifacts}/startup-unsafe.json"),
            0,
            "valid-replay",
        ),
        Step(
            "Find the unfair repeating execution",
            check(
                STARTUP,
                "Unfair",
                "EventuallyStarted",
                "--instance",
                "{artifacts}/startup.instance.json",
                "--trace",
                "{artifacts}/startup-unfair.json",
            ),
            1,
            "violation",
        ),
        Step(
            "Replay the lasso",
            ("replay", STARTUP, "{artifacts}/startup-unfair.json"),
            0,
            "valid-replay",
        ),
    ),
    "fencing": (
        Step("Check durable fencing", check(FENCING, "Safe", "NoStaleWrites"), 0, "holds"),
        Step(
            "Find a useful new-owner write",
            check(FENCING, "Safe", "NewOwnerWrote", "--trace", "{artifacts}/handoff.json"),
            0,
            "found",
        ),
        Step(
            "Replay successful handoff",
            ("replay", FENCING, "{artifacts}/handoff.json"),
            0,
            "valid-replay",
        ),
        Step(
            "Expose lease-only stale writes",
            check(FENCING, "LeaseOnly", "NoStaleWrites", "--trace", "{artifacts}/lease-only.json"),
            1,
            "violation",
        ),
        Step(
            "Replay the lease-only failure",
            ("replay", FENCING, "{artifacts}/lease-only.json"),
            0,
            "valid-replay",
        ),
        Step(
            "Expose forgotten fencing state",
            check(FENCING, "VolatileFence", "NoStaleWrites", "--trace", "{artifacts}/restart.json"),
            1,
            "violation",
        ),
        Step(
            "Replay the restart failure",
            ("replay", FENCING, "{artifacts}/restart.json"),
            0,
            "valid-replay",
        ),
        Step(
            "Distinguish lease grant from acknowledged fencing",
            check(FENCING, "Safe", "GrantAloneIsNotFence"),
            0,
            "found",
        ),
    ),
}


def render(name: str) -> str:
    """Render runnable Fish commands; arguments match the subprocess gate."""
    lines = ["set artifact_dir (mktemp -d)"]
    for step in CASES[name]:
        args = [
            f'"{arg.replace("{artifacts}", "$artifact_dir")}"'
            if "{artifacts}" in arg
            else shlex.quote(arg)
            for arg in step.args
        ]
        lines.extend(("", f"# {step.title}", "target/release/model-workbench " + " ".join(args)))
    return "\n".join(lines)

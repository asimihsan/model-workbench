"""One source of executable tutorial commands for documentation and validation."""

import shlex
from dataclasses import dataclass


@dataclass(frozen=True)
class Step:
    title: str
    args: tuple[str, ...]
    exit_code: int
    verdict: str
    stdout_markers: tuple[str, ...] = ()


@dataclass(frozen=True)
class RollbackExercise:
    model: str = "examples/rollback/rollback.model"
    baseline: str = "reorderable"
    alternative: str = "fifo"
    invariant: str = "ConvergedWhenQuiescent"
    completion: str = "Quiescent"
    work: int = 5_000_000
    trace: str = "rollback.trace.json"

    def native(self) -> tuple[Step, ...]:
        limit = ("--work-limit", str(self.work))
        trace = "{artifacts}/" + self.trace
        return (
            Step(
                "Expose reordered delivery",
                check(self.model, self.baseline, self.invariant, *limit, "--trace", trace),
                1,
                "violation",
            ),
            Step("Replay the failure", ("replay", self.model, trace, *limit), 0, "valid-replay"),
            Step(
                "Try the saved execution under FIFO",
                (
                    "contrast",
                    self.model,
                    "--mode",
                    "behavior",
                    "--property",
                    self.invariant,
                    "--baseline",
                    self.baseline,
                    "--alternative",
                    self.alternative,
                    "--baseline-trace",
                    trace,
                    *limit,
                ),
                0,
                "blocked",
                (
                    "baseline origin=supplied verdict=violation replay=verified",
                    "blocked call=3 source_state=2 action=deliver(",
                    "alternative verdict=holds states=6",
                ),
            ),
            Step(
                "Check FIFO independently",
                check(self.model, self.alternative, self.invariant, *limit),
                0,
                "holds",
            ),
            Step(
                "Find a completed delivery",
                check(self.model, self.alternative, self.completion, *limit),
                0,
                "found",
            ),
        )


ROLLBACK = RollbackExercise()
STARTUP = "examples/startup/startup.model"
FENCING = "examples/fencing/fencing.model"
TWO_PHASE_COMMIT = "examples/two-phase-commit/two_phase_commit.model"
WORKSHOP_CLAIMS = "examples/workshop-claims/workshop_claims.model"
DURABLE_INBOX = "examples/durable-inbox/durable_inbox.model"
BEN_OR = "examples/ben-or/one_round.model"
BEN_OR_SCHEDULES = "examples/ben-or/two_round_schedules.model"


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
    work_limit: int | None = None,
) -> tuple[Step, Step]:
    """Keep each teaching witness and its replay adjacent and independently named."""
    trace = "{artifacts}/" + stem + ".json"
    limits = ("--work-limit", str(work_limit)) if work_limit is not None else ()
    return (
        Step(
            f"{'Expose' if broken else 'Find'} {scenario}/{prop}",
            check(model, scenario, prop, *limits, "--trace", trace),
            int(broken) if exit_code is None else exit_code,
            "violation" if broken else "found",
        ),
        Step(f"Replay {scenario}/{prop}", ("replay", model, trace), 0, "valid-replay"),
    )


CASES: dict[str, tuple[Step, ...]] = {
    "rollback": ROLLBACK.native(),
    "ben-or-faults": (
        *recorded(BEN_OR, "Default", "SomeoneDecides", "ben-or-decision", work_limit=25_000_000),
        Step(
            "Check agreement with one fault",
            check(BEN_OR, "Default", "Agreement", "--work-limit", "25000000"),
            0,
            "holds",
        ),
        *recorded(
            BEN_OR,
            "TwoFaults",
            "Agreement",
            "ben-or-two-faults",
            broken=True,
            exit_code=0,
            work_limit=25_000_000,
        ),
    ),
    "ben-or-thresholds": (
        *recorded(
            BEN_OR,
            "EarlyBoth",
            "Agreement",
            "ben-or-both",
            broken=True,
            exit_code=0,
            work_limit=25_000_000,
        ),
        *(
            Step(
                f"Restore the {guard} threshold",
                (
                    "contrast",
                    BEN_OR,
                    "--mode",
                    "behavior",
                    "--property",
                    "Agreement",
                    "--baseline",
                    "EarlyBoth",
                    "--alternative",
                    alternative,
                    "--baseline-trace",
                    "{artifacts}/ben-or-both.json",
                    "--work-limit",
                    "70000000",
                    "--mermaid",
                    "{artifacts}/" + alternative + ".mmd",
                ),
                0,
                "blocked; alternative holds",
                (f"blocked call={call} ", "alternative verdict=holds "),
            )
            for guard, alternative, call in (
                ("endorsement", "EarlyDecide", 5),
                ("decision", "EarlyEndorse", 9),
            )
        ),
        Step(
            "Remove each safeguard separately and then both",
            (
                "sensitivity",
                BEN_OR,
                "--scenario",
                "Default",
                "--property",
                "Agreement",
                "--rules",
                "strictEndorse,strictDecide",
                "--pairs",
                "--work-limit",
                "70000000",
                "--cell-work-limit",
                "25000000",
                "--trace-dir",
                "{artifacts}",
            ),
            1,
            "joint violation",
            ("Agreement in Default (joint violation)",),
        ),
        Step(
            "Replay the joint violation against its derived model",
            ("replay", "{artifacts}/003.model", "{artifacts}/003-000.trace.json"),
            0,
            "valid-replay",
        ),
    ),
    "ben-or-two-rounds": (
        Step(
            "Check the original endorsement schedule",
            check(BEN_OR_SCHEDULES, "OriginalEndorsementSchedule", "Agreement"),
            0,
            "holds",
        ),
        *(
            step
            for scenario in ("RelaxedDecision", "RelaxedEndorsement")
            for prop in ("Agreement", "Finality")
            for step in recorded(
                BEN_OR_SCHEDULES, scenario, prop, f"{scenario}-{prop}", broken=True, exit_code=0
            )
        ),
    ),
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
            "Find an old value alongside the new lease",
            check(FENCING, "Safe", "GrantAloneIsNotFence"),
            0,
            "found",
        ),
        Step(
            "Challenge protection from the instant of grant",
            check(FENCING, "Safe", "GrantBlocksFirstOldWrite", "--trace", "{artifacts}/grant.json"),
            1,
            "violation",
        ),
        Step(
            "Replay the first old write after grant",
            ("replay", FENCING, "{artifacts}/grant.json"),
            0,
            "valid-replay",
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

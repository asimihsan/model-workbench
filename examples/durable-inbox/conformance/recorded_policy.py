"""Compare a completed recording with the pinned Durable Inbox policy rules."""

import signal
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

from inbox_records import SplitDisposition
from plan import SOURCE, require, sha256
from record_inbox import Checkpoint, Command, Observation, Phase, Recording

Policy = Literal["Safe", "Split"]
Assessment = Literal["matched", "mismatch", "unresolved"]


@dataclass(frozen=True)
class Comparison:
    scenario: Policy
    status: Assessment
    step: int | None = None
    action: str | None = None
    expected: Observation | None = None
    observed: Observation | None = None
    differences: tuple[str, ...] = ()
    reason: str | None = None


@dataclass
class ProjectedPolicy:
    scenario: Policy
    phase: Phase = "Running"
    submitted: set[str] = field(default_factory=set)
    rows: dict[str, int] = field(default_factory=dict)
    markers: set[str] = field(default_factory=set)
    pending: str | None = None

    def observe(self, reply: SplitDisposition | None = None) -> Observation:
        return Observation(self.phase, self.rows.copy(), sorted(self.markers), reply)

    def step(self, command: Command) -> tuple[str, Observation | None]:
        name, request = command.name, command.request
        reply = None
        if name == "submit" and request is not None and request not in self.submitted:
            self.submitted.add(request)
        elif name == "deliver" and request in self.submitted and self.phase != "Down":
            assert request is not None
            if request in self.markers:
                name = "duplicate"
                reply = "deduplicated"
            elif self.scenario == "Safe":
                # The same caller input demands a joint effect and marker observation.
                name = "commit"
                self.rows[request] = min(2, self.rows.get(request, 0) + 1)
                self.markers.add(request)
                reply = "applied"
            elif self.pending is None:
                name = "apply"
                self.rows[request] = min(2, self.rows.get(request, 0) + 1)
                self.pending = request
                reply = "effect_committed"
            else:
                return name, None
        elif (
            name == "record_marker"
            and request is not None
            and request == self.pending
            and self.phase != "Down"
        ):
            name = "recordMarker"
            self.markers.add(request)
            self.pending = None
            reply = "applied"
        elif name == "crash" and self.phase == "Running":
            self.phase = "Down"
            self.pending = None
        elif name == "recover" and self.phase == "Down":
            self.phase = "Restarted"
        else:
            return name, None
        return name, self.observe(reply)


@dataclass
class ReceiverProcess:
    pid: int
    generation: int = 1
    down: bool = False

    def verify(self, checkpoint: Checkpoint) -> None:
        pid = checkpoint.pid
        require(pid is not None and pid > 0, "missing receiver PID")
        assert pid is not None
        action = checkpoint.command.name
        if action == "crash":
            require(not self.down and self.generation == 1, "unexpected receiver death")
            self.down = True
        elif action == "recover":
            require(self.down and pid != self.pid, "restart without a new receiver PID")
            self.down = False
            self.generation += 1
            self.pid = pid
        expected_exit = -signal.SIGKILL if self.down else None
        require(
            (pid, checkpoint.generation, checkpoint.exit_code)
            == (self.pid, self.generation, expected_exit),
            "receiver process evidence disagrees with the recorded boundary",
        )


def compare(
    recording: Recording, scenario: Policy, source: Path, *, max_steps: int | None = None
) -> Comparison:
    require(scenario in {"Safe", "Split"}, "unsupported recording scenario")
    require(sha256(source) == SOURCE, "recording adapter requires the pinned model source")
    commands = tuple(checkpoint.command for checkpoint in recording.checkpoints)
    require(
        len(commands) <= len(recording.schedule)
        and commands == recording.schedule[: len(commands)],
        "recorded inputs disagree with the supplied schedule",
    )
    require(max_steps is None or max_steps >= 0, "negative comparison budget")
    model = ProjectedPolicy(scenario)
    initial = model.observe()
    if recording.initial is None:
        require(not commands, "recorded commands without an initial observation")
        return Comparison(scenario, "unresolved", reason="missing_initial_observation")
    pid = recording.initial_pid
    require(pid is not None and pid > 0, "missing initial receiver PID")
    assert pid is not None
    process = ReceiverProcess(pid)
    if initial != recording.initial:
        return Comparison(scenario, "mismatch", 0, "initial", initial, recording.initial)
    for index, checkpoint in enumerate(recording.checkpoints, start=1):
        if max_steps is not None and index > max_steps:
            return Comparison(scenario, "unresolved", reason="step_limit")
        process.verify(checkpoint)
        action, expected = model.step(checkpoint.command)
        observed = checkpoint.observed
        projected = Observation(
            observed.phase,
            {request: min(2, rows) for request, rows in observed.application_rows.items()},
            observed.markers,
            observed.reply,
        )
        if expected is None:
            return Comparison(
                scenario, "mismatch", index, action, observed=observed, reason="disabled_action"
            )
        differences = tuple(
            field
            for field in ("markers", "application_rows", "phase", "reply")
            if getattr(expected, field) != getattr(projected, field)
        )
        if differences:
            return Comparison(scenario, "mismatch", index, action, expected, observed, differences)
    if recording.interruption is not None or len(commands) < len(recording.schedule):
        return Comparison(scenario, "unresolved", reason="incomplete_recording")
    return Comparison(scenario, "matched")

"""Normalize the independent Durable Inbox process recordings."""

from recording_exports.contract import (
    Capture,
    Export,
    Json,
    action,
    atom,
    atom_binding,
    command,
    literal,
    mapping,
    process_transition,
    require,
)

REVISION = "durable-inbox-sqlite-observation/1"
REQUESTS = ("First", "Second")
CHECKPOINTS = {"submit", "crash", "recover"}
DELIVERIES = {"deliver", "record_marker"}


def observation_mapping() -> Json:
    return mapping(
        REVISION,
        ["phase", "inbox", "applications"],
        [
            command("submit", ["request"], action("submit", literal("checkpoint"), request=True)),
            command(
                "deliver",
                ["request"],
                action("commit", literal("applied"), request=True),
                action("apply", literal("effect_committed"), request=True),
                action("duplicate", literal("deduplicated"), request=True),
            ),
            command(
                "record_marker",
                ["request"],
                action("recordMarker", literal("applied"), request=True),
            ),
            command("crash", [], action("crash", literal("checkpoint"))),
            command("recover", [], action("recover", literal("checkpoint"))),
        ],
    )


def observed(physical: Json) -> list[Json]:
    phase = physical["phase"]
    markers = physical["markers"]
    rows = physical["application_rows"]
    require(phase in ("Running", "Down", "Restarted"), "invalid observed phase")
    require(
        isinstance(markers, list)
        and len(markers) == len(set(markers))
        and all(marker in REQUESTS for marker in markers),
        "invalid observed marker set",
    )
    require(
        isinstance(rows, dict)
        and all(
            request in REQUESTS and type(count) is int and count > 0
            for request, count in rows.items()
        ),
        "invalid observed application rows",
    )
    counts = ("Never", "Once", "Repeated")
    return [
        atom_binding("phase", "Phase", phase),
        {
            "name": "inbox",
            "value": {
                "kind": "set",
                "value": [atom("Request", request) for request in REQUESTS if request in markers],
            },
        },
        {
            "name": "applications",
            "value": {
                "kind": "map",
                "value": [
                    [atom("Request", request), atom("Count", counts[min(rows.get(request, 0), 2)])]
                    for request in REQUESTS
                ],
            },
        },
    ]


def steps(raw: Json) -> list[Json]:
    result: list[Json] = []
    expected_commands = raw["schedule"]
    checkpoints = raw["checkpoints"]
    require(len(checkpoints) <= len(expected_commands), "extra recorded Inbox input")
    for expected, checkpoint in zip(expected_commands, checkpoints, strict=False):
        require(expected == checkpoint["command"], "Inbox checkpoint does not match caller input")
        name, request = expected["name"], expected["request"]
        require(name in CHECKPOINTS | DELIVERIES, "unknown recorded Inbox command")
        needs_request = name in {"submit", *DELIVERIES}
        require(
            request in REQUESTS if needs_request else request is None,
            "invalid Inbox input identity",
        )
        physical = checkpoint["observed"]
        disposition = physical["reply"]
        if name in CHECKPOINTS:
            require(disposition is None, "unexpected transport reply at Inbox checkpoint")
            reply = "checkpoint"
        else:
            require(
                disposition is None
                or disposition in {"applied", "deduplicated", "effect_committed"},
                "unexpected Inbox delivery reply",
            )
            reply = disposition
        result.append(
            {
                "command": name,
                "arguments": [atom_binding("request", "Request", request)] if needs_request else [],
                "reply": reply,
                "destination": observed(physical),
            }
        )
    return result


def verify_volatile_retry(recorded: Json) -> None:
    require(
        recorded["schedule"]
        == [
            {"name": "submit", "request": "First"},
            {"name": "deliver", "request": "First"},
            {"name": "deliver", "request": "First"},
            {"name": "crash", "request": None},
            {"name": "recover", "request": None},
            {"name": "deliver", "request": "First"},
        ]
        and len(recorded["checkpoints"]) == 6,
        "Inbox volatile control lacks both retries and restart",
    )
    before, after = (recorded["checkpoints"][index]["observed"] for index in (2, 5))
    require(
        (before["reply"], before["application_rows"], before["markers"])
        == ("deduplicated", {"First": 1}, [])
        and (after["reply"], after["application_rows"], after["markers"])
        == ("applied", {"First": 2}, []),
        "Inbox volatile control did not observe the expected retry effects",
    )


def exports(raw: Json, source_sha256: str, revision: str) -> tuple[Json, list[Export]]:
    require(
        raw["source_sha256"] == source_sha256
        and raw["checkout_revision"] == revision
        and raw["status"] == "controls_confirmed"
        and raw["comparison_basis"] == "bounded_pre_ack_policy_reference",
        "Inbox capture source or revision differs",
    )
    capture = Capture(source_sha256, revision, raw["scope"], "AtMostOnce")
    known = {
        "split_schedule": ("Split", "matched", "split"),
        "same_split_recording_against_atomic": ("Safe", "mismatch", "split"),
        "atomic": ("Safe", "matched", "durable"),
        "commit_before_crash": ("Split", "matched", "split"),
        "second_request_first": ("Safe", "matched", "durable"),
    }
    controls = {
        "volatile_after_restart": ("Safe", "mismatch", "volatile"),
        "observation_timeout": ("Safe", "unresolved", "durable"),
    }
    if any(item["name"] in controls for item in raw["cases"]):
        known.update(controls)
    require(
        {item["name"] for item in raw["cases"]} == known.keys() and len(raw["cases"]) == len(known),
        "Inbox capture case inventory differs",
    )
    split_origins = [
        item["recording"]
        for item in raw["cases"]
        if item["name"] in {"split_schedule", "same_split_recording_against_atomic"}
    ]
    require(
        split_origins[0] == split_origins[1], "Inbox policy comparison must use the same capture"
    )
    cases: list[Export] = []
    for item in raw["cases"]:
        name = item["name"]
        scenario, outcome, receiver = known[name]
        recorded = item["recording"]
        original = item["comparison"]
        require(
            original["scenario"] == scenario and original["status"] == outcome,
            "independent Inbox comparison disagrees",
        )
        require(recorded["receiver"] == receiver, "Inbox receiver variant differs")
        verify_process(recorded)
        samples = steps(recorded)
        complete = (
            recorded["interruption"] is None
            and len(samples) == len(recorded["schedule"])
            and all(step["reply"] is not None for step in samples)
        )
        if outcome == "unresolved":
            require(
                not complete
                and original["reason"] == "incomplete_recording"
                and recorded["interruption"] == "injected SQLite observation timeout after delivery"
                and recorded["interrupted_reply"] == "applied"
                and len(samples) == 1
                and recorded["schedule"][:2]
                == [
                    {"name": "submit", "request": "First"},
                    {"name": "deliver", "request": "First"},
                ],
                "Inbox timeout control lacks its interrupted delivery",
            )
        else:
            require(complete, "incomplete Inbox qualification capture")
        if name == "volatile_after_restart":
            verify_volatile_retry(recorded)
        expected_step = {
            "mismatch": 2,
            "matched": len(samples),
            "unresolved": len(samples) + 1,
        }[outcome]
        require(
            original["step"] == (expected_step if outcome == "mismatch" else None),
            "independent Inbox discrepancy is at another step",
        )
        policy = "Atomic" if scenario == "Safe" else "EffectFirst"
        cases.append(
            Export(
                name,
                capture.recording(
                    scenario,
                    policy,
                    REVISION,
                    observed(recorded["initial"]),
                    samples,
                    complete=complete,
                ),
                outcome,
                expected_step,
                receiver,
                "Split" if name == "same_split_recording_against_atomic" else None,
                "AtMostOnce" if name == "same_split_recording_against_atomic" else None,
            )
        )
    return observation_mapping(), cases


def verify_process(recording: Json) -> None:
    pid = recording["initial_pid"]
    require(type(pid) is int and pid > 0, "missing initial Inbox receiver")
    generation, down = 1, False
    for row in recording["checkpoints"]:
        action_name = row["command"]["name"]
        if action_name == "crash":
            require(generation == 1 and not down, "unexpected Inbox crash")
            down = True
        restarted = action_name == "recover"
        if restarted:
            require(down, "Inbox restart lacks a prior crash")
            down = False
            generation += 1
        pid = process_transition(pid, row["pid"], row["exit_code"], restarted=restarted, down=down)
        expected_phase = "Down" if down else "Running" if generation == 1 else "Restarted"
        require(
            type(row["generation"]) is int
            and row["generation"] == generation
            and row["observed"]["phase"] == expected_phase,
            "Inbox receiver lifecycle differs",
        )

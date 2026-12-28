"""Normalize recorded SQLite calls and replies from the Replay Identity receiver."""

from pathlib import Path

from recording_exports.contract import (
    Capture,
    Export,
    Json,
    action,
    atom,
    atom_binding,
    command,
    digest,
    literal,
    load,
    mapping,
    process_transition,
    require,
)

REVISION = "replay-identity-sqlite-observation/1"
SCOPE = {
    "Policy": ["MatchGeneration", "IgnoreGeneration"],
    "Generation": ["Original", "Renewed"],
    "Position": ["Empty", "First", "Second"],
    "Process": ["Connected", "Down", "Disconnected"],
    "Reset": ["Unrequested", "Requested", "Accepted"],
    "Ack": ["None", "Rejected", "AcceptedStale", "AcceptedFresh"],
}
COMMANDS = {
    "request_reset": ("requestReset", "reset_requested"),
    "accept_reset": ("acceptReset", "reset_persisted"),
    "connect": ("reconnect", "connected"),
    "crash": ("crash", "sigkill"),
    "restart": ("restart", "new_process"),
}
ACK_INPUTS = {(0, 2): "receiveOriginalAck", (1, 1): "confirmFirst", (1, 2): "confirmSecond"}
EVENTS = {(0, 2): "sendOriginalSecond", (1, 1): "replayFirst", (1, 2): "replaySecond"}


def arguments(generation: int, position: int) -> list[Json]:
    return [
        atom_binding("generation", "Generation", SCOPE["Generation"][generation]),
        atom_binding("position", "Position", SCOPE["Position"][position]),
    ]


def observation_mapping() -> Json:
    acknowledgment = {
        "kind": "destination",
        "field": "lastAck",
        "cases": [
            {"value": atom("Ack", "Rejected"), "reply": "ack:rejected"},
            {"value": atom("Ack", "AcceptedStale"), "reply": "ack:accepted"},
            {"value": atom("Ack", "AcceptedFresh"), "reply": "ack:accepted"},
        ],
    }
    return mapping(
        REVISION,
        ["generation", "cursor", "reset"],
        [
            command(
                "next",
                [],
                *(action(name, literal(f"event:{g}:{p}")) for (g, p), name in EVENTS.items()),
            ),
            command(
                "confirm",
                ["generation", "position"],
                *(
                    action(name, acknowledgment, selector=tuple(arguments(g, p)))
                    for (g, p), name in ACK_INPUTS.items()
                ),
            ),
            *(
                command(name, [], action(pair[0], literal(pair[1])))
                for name, pair in COMMANDS.items()
            ),
        ],
    )


def observed(durable: Json) -> list[Json]:
    result: list[Json] = []
    for field, sort in (("generation", "Generation"), ("cursor", "Position"), ("reset", "Reset")):
        value = durable[field]
        require(value in SCOPE[sort], "invalid Replay Identity observation")
        result.append(atom_binding(field, sort, value))
    return result


def sample(step: Json) -> Json:
    raw_input = step["command"]
    raw_reply = step["reply"]
    match raw_input, raw_reply:
        case ["next"], ["event", g, p] if type(g) is int and type(p) is int and (g, p) in EVENTS:
            name, inputs, reply = "next", [], f"event:{g}:{p}"
        case ["confirm", g, p], ["ack", ack] if (
            type(g) is int
            and type(p) is int
            and (g, p) in ACK_INPUTS
            and ack in ("accepted", "rejected")
        ):
            name, inputs, reply = "confirm", arguments(g, p), f"ack:{ack}"
        case [name], [reply] if name in COMMANDS and reply == COMMANDS[name][1]:
            inputs = []
        case _:
            raise ValueError("unmapped Replay Identity command or reply")
    return {
        "command": name,
        "arguments": inputs,
        "reply": reply,
        "destination": observed(step["durable"]),
    }


def verify_physical_steps(recording: Json) -> None:
    pid = recording["initial_pid"]
    require(type(pid) is int and pid > 0, "missing initial Replay Identity process")
    for step in recording["steps"]:
        name = step["command"][0]
        pid = process_transition(
            pid, step["pid"], step["exitcode"], restarted=name == "restart", down=name == "crash"
        )


def exports(
    raw: Json,
    source_sha256: str,
    revision: str,
    capture_path: Path,
) -> tuple[Json, list[Export]]:
    recording = raw["recording"]
    identity = recording["identity"]
    root = capture_path.parent
    case, case_sha256 = load(root / "case.json")
    trace_sha256 = digest((root / "bound.trace.json").read_bytes())
    require(
        raw["schema"] == "model-workbench/replay-identity-recording/v1"
        and raw["observation_fields"] == ["generation", "cursor", "reset"]
        and raw["model_case_sha256"] == case_sha256
        and case["engine"]["revision"] == revision
        and case["source_sha256"] == source_sha256
        and identity["source_sha256"] == source_sha256
        and identity["revision"] == revision
        and identity["scenario"] == "Bound"
        and identity["property_name"] == "DeliveredAfterStale"
        and identity["trace_sha256"] == trace_sha256,
        "Replay Identity capture origin, source or revision differs",
    )
    origins = [row for row in case["cases"] if row["scenario"] == "Bound"]
    require(
        len(origins) == 1
        and origins[0]["trace_file"] == "bound.trace.json"
        and origins[0]["property"] == identity["property_name"]
        and origins[0]["trace"]["sha256"] == trace_sha256,
        "Replay Identity origin trace differs",
    )
    report, _ = load(root / "sqlite.json")
    require(
        report["first_policy_difference"] == 8
        and report["revision"] == revision
        and report["model_case_sha256"] == case_sha256
        and report["source_sha256"] == source_sha256
        and report["bound"]["matched"] is True
        and report["unbound"]["matched"] is True,
        "independent Replay Identity control differs",
    )
    finding = raw["finding"]
    complete = recording["end"] == ["end"] and recording["interruption"] is None
    require(
        complete
        and finding["outcome"] == "matched"
        and finding["field"] is None
        and finding["position"] == len(recording["steps"]),
        "incomplete or conflicting Replay Identity capture",
    )
    verify_physical_steps(recording)
    initial = observed(recording["initial"])
    samples = [sample(step) for step in recording["steps"]]
    capture = Capture(source_sha256, revision, SCOPE, "CursorWithinReplay")
    return observation_mapping(), [
        Export(
            "bound",
            capture.recording(
                "Bound", "MatchGeneration", REVISION, initial, samples, complete=complete
            ),
            "matched",
            len(samples),
            "bound",
            "Bound",
            identity["property_name"],
        ),
        Export(
            "unbound_contrast",
            capture.recording(
                "Unbound", "IgnoreGeneration", REVISION, initial, samples, complete=complete
            ),
            "mismatch",
            8,
            "bound",
            "Bound",
            identity["property_name"],
        ),
    ]

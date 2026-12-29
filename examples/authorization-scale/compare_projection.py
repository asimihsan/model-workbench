# SPDX-License-Identifier: MPL-2.0
"""Compare full, projected or prefix-pruned authorization checks under identical limits."""

import argparse
import hashlib
import io
import json
import math
import os
import re
import statistics
import subprocess
import sys
from collections import Counter
from dataclasses import asdict, dataclass, replace
from pathlib import Path
from typing import cast

from compare_safety_batch import decimal, sha256
from generate import LEVELS, near_small, source_for
from measure_process import Measurement, run_process
from projection_activation import (
    INDEX_CACHE_SCOPE,
    verify_index_cache_control,
    verify_indexed_pair_activity,
)
from repaired_counts import repaired_class_counts, repaired_class_totals, repaired_counts

SCHEMA = "model-workbench-lab/safety-projection/v1"
EMPTY_CACHE = "projected-classes-empty-cache"
PLAIN_CACHE = "projected-empty-cache"
INDEXED_CACHE = "projected-classes-indexed-empty-cache"
BOUNDED_CLASS_CACHES = {EMPTY_CACHE, INDEXED_CACHE}
CLASS_DELTA = "projected-classes-delta-cache"
PLAIN_DELTA = "projected-delta-cache"
CACHE_MODES = {PLAIN_CACHE, *BOUNDED_CLASS_CACHES}
DELTA_MODES = {CLASS_DELTA, PLAIN_DELTA}
CLASS_PREFIX = "projected-classes-prefix"
CLASS_MEMBERSHIP = "projected-classes-membership"
CLASS_BINDING_MODES = {CLASS_PREFIX, CLASS_MEMBERSHIP, INDEXED_CACHE}
CLASS_MODES = {"projected-classes", EMPTY_CACHE, CLASS_DELTA, *CLASS_BINDING_MODES}
CANDIDATES = (
    "projected",
    "prefix",
    "projected-prefix",
    "projected-symmetry",
    "projected-classes",
    EMPTY_CACHE,
    INDEXED_CACHE,
    PLAIN_CACHE,
    CLASS_DELTA,
    PLAIN_DELTA,
    CLASS_MEMBERSHIP,
)
REPRESENTATIVE_MODES = (set(CANDIDATES) | {CLASS_PREFIX}) - {"prefix"}
SYMMETRY_SWAPS = {"small": ("Role", "Viewer", "Role2"), "medium": ("User", "U2", "U3")}
SYMMETRIC_GRAPHS = {"small": (1_573, 6_862), "medium": (16_381, 69_215)}
APPROVAL_SCOPE = "approval-membership"
PLACEMENT_SCOPES = {
    name: scope for name, scope in near_small().items() if name.startswith("small-plus-workspaces-")
}
AUTHORIZATION_SCOPES = LEVELS | PLACEMENT_SCOPES
SYMMETRY_CLASSES = {
    APPROVAL_SCOPE: (("Reviewer", ("FirstReviewer", "SecondReviewer")),),
    INDEX_CACHE_SCOPE: (("Peer", ("First", "Second")),),
    "small": (("Role", ("Viewer", "Role2")),),
    "medium": (("User", ("U2", "U3")), ("Role", ("Viewer", "Role2", "Role3"))),
    "large": (("User", ("U2", "U3", "U4", "U5")), ("Role", ("Viewer", "Role2", "Role3"))),
    "stress": (
        ("User", ("U2", "U3", "U4", "U5", "U6", "U7")),
        ("Role", ("Viewer", "Role2", "Role3", "Role4", "Role5")),
    ),
}
SYMMETRY_CLASSES.update(dict.fromkeys(PLACEMENT_SCOPES, SYMMETRY_CLASSES["small"]))
JOINT_WITNESS = ["issue", "accept", "delegate", "review", "promote"]
PRUNED_MODES = {"prefix", "projected-prefix", *CLASS_BINDING_MODES}
REPRESENTATIVES = {
    "tiny": 13,
    "small": 2_937,
    "medium": 30_187,
    "large": 197_411,
    "stress": 1_943_621,
}
PHYSICAL_EDGES = {
    "tiny": 32,
    "small": 12_772,
    "medium": 127_218,
    "large": 888_490,
    "stress": 8_324_932,
}
RESOURCE_TARGETS = {
    "tiny": (10, 500_000_000),
    "small": (10, 500_000_000),
    "medium": (10, 500_000_000),
    "large": (60, 2_000_000_000),
    "stress": (300, 7_000_000_000),
    **dict.fromkeys(PLACEMENT_SCOPES, (10, 500_000_000)),
}


@dataclass(frozen=True)
class RetentionLimits:
    keys: int
    ordinals: int

    @classmethod
    def parse(cls, text: str) -> RetentionLimits:
        if not re.fullmatch(r"[0-9]{1,5},[0-9]{1,7}", text):
            raise argparse.ArgumentTypeError("expected bounded empty-cache KEYS,ORDINALS")
        keys, ordinals = map(int, text.split(","))
        if keys > 16_384 or ordinals > 1_048_576:
            raise argparse.ArgumentTypeError("empty-cache limits exceed supported maxima")
        return cls(keys, ordinals)

    def receipt(self) -> dict[str, str]:
        return {"keys": str(self.keys), "ordinals": str(self.ordinals)}


@dataclass(frozen=True)
class SourceControl:
    model: str
    scenario: str
    property: str
    graph: tuple[int, int]


@dataclass(frozen=True)
class CacheControl(SourceControl):
    actions: int
    slots: int
    minimum_group_work: int
    bindings_per_state: int
    expect_hits: bool


CACHE_CONTROLS: dict[str, CacheControl] = {
    "inbox-safe": CacheControl(
        "examples/durable-inbox/durable_inbox.model",
        "Safe",
        "AtMostOnce",
        (27, 72),
        8,
        8,
        1,
        14,
        True,
    ),
    "unique-guard": CacheControl(
        "examples/authorization-scale/unique_guard_benchmark.model",
        "Measure",
        "Defined",
        (1 << 12, 12 * (1 << 11)),
        1,
        1,
        12,
        12,
        False,
    ),
}


SOURCE_CONTROLS: dict[str, SourceControl] = {
    **CACHE_CONTROLS,
    INDEX_CACHE_SCOPE: SourceControl(
        "examples/authorization-scale/index_cache_control.model",
        "Queued",
        "DeliveryRequiresTicket",
        (2, 2),
    ),
    APPROVAL_SCOPE: SourceControl(
        "examples/authorization-scale/approval_membership_control.model",
        "Review",
        "RecordedMatchesEndorsement",
        (5, 6),
    ),
}


@dataclass(frozen=True)
class Request:
    revision: str
    source_sha256: str
    scope: str
    scenario: str
    property: str
    limit: int


@dataclass(frozen=True)
class Result:
    outcome: str
    cutoff: str | None
    work: int | None
    search_work: int
    replay_work: int | None
    analysis_work: int | None
    states: int
    edges: int
    depth: int | None
    binding_candidates: int | None
    prefix_rejections: int | None


PRODUCT_ROOTS = (b"Cargo.toml", b"Cargo.lock", b"rust-toolchain.toml")
WALK_EXCLUDED = {b"target", b"dist", b"node_modules", b".git", b".jj", b".cache"}


def product_path(path: bytes) -> bool:
    parts = path.split(b"/")
    if path in PRODUCT_ROOTS:
        return True
    if len(parts) == 3 and parts[0] == b"crates" and parts[2] in {b"Cargo.toml", b"build.rs"}:
        return True
    if parts[0] == b"examples":
        walked = parts[1:]
    elif len(parts) >= 4 and parts[0] == b"crates" and parts[2] == b"src":
        walked = parts[3:]
    else:
        return False
    name = parts[-1]
    stem, _, extension = name.rpartition(b".")
    return not WALK_EXCLUDED.intersection(walked) and (
        name == b"Cargo.toml" or (bool(stem) and extension in {b"rs", b"model", b"grammar"})
    )


def frozen_product_source(revision: str, root: Path) -> str:
    """Independently reconstruct the Lab's product digest from the Git tree."""
    listing = subprocess.run(
        [
            "git",
            "ls-tree",
            "-rz",
            revision,
            "--",
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            "crates",
            "examples",
        ],
        cwd=root,
        capture_output=True,
        check=True,
        timeout=30,
    )
    listed: dict[bytes, bytes] = {}
    for row in listing.stdout.rstrip(b"\0").split(b"\0"):
        metadata, path = row.split(b"\t", 1)
        if product_path(path):
            mode, kind, oid = metadata.split()
            if mode not in {b"100644", b"100755"} or kind != b"blob":
                raise ValueError("expected ordinary product source files in the frozen tree")
            listed[path] = oid
    if any(path not in listed for path in PRODUCT_ROOTS):
        raise ValueError("the frozen revision has an incomplete product tree")
    ordered = sorted(listed, key=lambda path: path.split(b"/"))
    objects = subprocess.run(
        ["git", "cat-file", "--batch"],
        cwd=root,
        input=b"".join(listed[path] + b"\n" for path in ordered),
        capture_output=True,
        check=True,
        timeout=30,
    )
    stream = io.BytesIO(objects.stdout)
    digest = hashlib.sha256(b"workbench-product-source-v1\0")
    for path in ordered:
        oid, kind, size_field = stream.readline().split()
        if oid != listed[path] or kind != b"blob":
            raise ValueError("Git returned a different product source object")
        size = int(size_field)
        content = stream.read(size)
        if len(content) != size or stream.read(1) != b"\n":
            raise ValueError("incomplete Git product source object")
        digest.update(path + b"\0")
        digest.update(content)
        digest.update(b"\0")
    if stream.read(1):
        raise ValueError("unexpected extra Git product source records")
    return digest.hexdigest()


def identity(
    executable: Path, revision: str, source_digest: str, *, shared_lab: bool = False
) -> dict[str, object]:
    result = subprocess.run([executable, "identity"], capture_output=True, timeout=30, check=True)
    value = json_object(result.stdout)
    raw = value.get("build_features")
    features = set(raw.split(",")) - {"", "DEFAULT"} if isinstance(raw, str) else set()
    expected = {"BEHAVIORAL_REDUCTION_STUDY"}
    if shared_lab:
        expected.add("SHARED_SAFETY_STUDY")
    if (
        value.get("build_revision") != revision
        or value.get("build_source_protocol") != "workbench-product-source-v1"
        or value.get("build_source_sha256") != source_digest
        or value.get("build_profile") != "release"
        or value.get("allocator") != "system"
        or value.get("phase_events") is not False
        or features != expected
        or value.get("binary_sha256") != sha256(executable)
    ):
        raise ValueError("use one revision-stamped system-allocator projection release binary")
    return value


def json_object(source: str | bytes) -> dict[str, object]:
    value: object = json.loads(source)
    if not isinstance(value, dict) or not all(isinstance(key, str) for key in value):
        raise ValueError("the lab must emit a JSON object")
    return cast("dict[str, object]", value)


def validate(
    mode: str,
    request: Request,
    row: dict[str, object],
    *,
    require_named_replay: bool = False,
    cache_limits: RetentionLimits | None = None,
) -> Result:
    expected = {
        "schema": SCHEMA,
        "mode": mode,
        "revision": request.revision,
        "source_sha256": request.source_sha256,
        "scenario": request.scenario,
        "property": request.property,
        "limit": str(request.limit),
        "phase_events": False,
        "count_basis": "representative" if mode in REPRESENTATIVE_MODES else "labeled",
    }
    if any(row.get(key) != value for key, value in expected.items()):
        raise ValueError("projection study identity does not match the campaign")
    if cache_limits is None and "empty_cache_limits" in row:
        raise ValueError("explicit empty-cache limits require a matched retention campaign")
    if cache_limits is not None and (
        mode not in BOUNDED_CLASS_CACHES or row.get("empty_cache_limits") != cache_limits.receipt()
    ):
        raise ValueError("empty-cache limits differ from the requested retention profile")
    if mode == "projected-symmetry":
        if row.get("atom_swap") != list(SYMMETRY_SWAPS[request.scope]):
            raise ValueError("projection study used a different atom swap")
    elif "atom_swap" in row:
        raise ValueError("unexpected atom swap")
    if mode in CLASS_MODES:
        classes = [[sort, list(members)] for sort, members in SYMMETRY_CLASSES[request.scope]]
        if row.get("atom_classes") != classes:
            raise ValueError("projection study used different atom classes")
    elif "atom_classes" in row:
        raise ValueError("unexpected atom classes")
    outcome, cutoff = row.get("outcome"), row.get("cutoff")
    work_field, replay_field = row.get("work"), row.get("replay_work")
    depth = row.get("witness_depth")
    if not isinstance(outcome, str):
        raise TypeError("projection outcome must be a string")
    if outcome != "violation" and "witness_actions" in row:
        raise ValueError("only a checked violation can report witness actions")
    search = decimal(row.get("search_work"))
    replay = decimal(replay_field) if replay_field is not None else None
    work = decimal(work_field) if work_field is not None else None
    analysis_field = row.get("analysis_work")
    analysis = decimal(analysis_field) if analysis_field is not None else None
    if mode == "ordinary":
        if analysis is not None:
            raise ValueError("the ordinary arm cannot report projection analysis work")
    elif analysis is None or analysis > search:
        raise ValueError("projection analysis work is missing or exceeds search work")

    states = decimal(row.get("states"))
    edges = decimal(row.get("generated_named_edges"))
    if mode in CACHE_MODES:
        cache = row["empty_cache"]
        if cache is None:
            if cutoff != "planning":
                raise ValueError("empty-cache traversal did not report cache accounting")
        elif isinstance(cache, dict) and set(cache) == {
            "hits",
            "charged_work",
            "retained_keys",
            "retained_ordinals",
        }:
            hits = decimal(cache["hits"])
            charged = decimal(cache["charged_work"])
            keys = decimal(cache["retained_keys"])
            ordinals = decimal(cache["retained_ordinals"])
            control = CACHE_CONTROLS.get(request.scope)
            if mode == INDEXED_CACHE:
                # An indexed group can complete after scanning an empty collection.
                # Candidate charges are validated independently below.
                minimum_group_work, binding_work = 1, 0
                actions, slots = (2, 2) if request.scope == APPROVAL_SCOPE else (10, 4)
                expect_hits = True if request.scenario != "JointPromotion" else None
            elif control is None:
                scope = AUTHORIZATION_SCOPES[request.scope]
                minimum_group_work = scope.users * min(scope.workspaces, scope.channels)
                binding_work = (
                    states
                    * scope.users
                    * (5 * scope.workspaces + scope.channels * (scope.roles + 4))
                )
                actions, slots, expect_hits = 10, 4, True
            else:
                minimum_group_work = control.minimum_group_work
                binding_work = states * control.bindings_per_state
                actions, slots, expect_hits = control.actions, control.slots, control.expect_hits
            retention = cache_limits or RetentionLimits(16_384, 1_048_576)
            if (
                cutoff == "planning"
                or (
                    expect_hits is not None
                    and (
                        cache_limits is None
                        or (
                            mode == INDEXED_CACHE
                            and retention == RetentionLimits(16_384, 1_048_576)
                        )
                    )
                    and cutoff is None
                    and (hits > 0) != expect_hits
                )
                or (
                    mode == INDEXED_CACHE
                    and request.scope == APPROVAL_SCOPE
                    and retention == RetentionLimits(16_384, 1_048_576)
                    and cutoff is None
                    and (hits, keys, ordinals) != (4, 3, 5)
                )
                or (
                    cache_limits is None
                    and control is not None
                    and not expect_hits
                    and cutoff is None
                    and (keys, ordinals) != (1, 1)
                )
                or not hits * minimum_group_work <= charged <= search - (analysis or 0)
                or hits + keys > actions * states
                or (outcome == "holds" and search - (analysis or 0) < binding_work)
                or (hits == 0 and charged != 0)
                or (keys == 0 and (hits != 0 or ordinals != 0))
                or keys > retention.keys
                or ordinals > min(slots * keys, retention.ordinals)
            ):
                raise ValueError("empty-cache accounting exceeds the traversal or storage bounds")
        else:
            raise ValueError("expected bounded empty-cache counters")
    elif "empty_cache" in row:
        raise ValueError("unexpected empty-cache counters")
    if mode in DELTA_MODES:
        validate_delta_cache(
            row["delta_cache"],
            request,
            states,
            edges,
            cutoff,
            traversal_work=search - (analysis or 0) if outcome == "holds" else None,
        )
    elif "delta_cache" in row:
        raise ValueError("unexpected delta-cache counters")
    if search > request.limit:
        raise ValueError("search exceeded the work allowance")
    if replay is None or work is None:
        if not (
            mode == "ordinary"
            and outcome == "cutoff"
            and cutoff == "replay"
            and work is None
            and replay is None
        ):
            raise ValueError("missing work receipt")
    elif work != search + replay or work > request.limit:
        raise ValueError("work phases disagree or exceed the work allowance")

    candidates, rejections = None, None
    if mode in PRUNED_MODES:
        candidates = decimal(row.get("binding_candidates"))
        rejections = decimal(row.get("prefix_rejections"))
        # This fixture has only deterministic updates, so a visited candidate
        # yields at most one edge or one rejection.
        if edges + rejections > candidates or (analysis or 0) + candidates > search:
            raise ValueError("binding candidate counts disagree with charged work")
    elif "binding_candidates" in row or "prefix_rejections" in row:
        raise ValueError("unexpected prefix counters")
    if outcome == "cutoff":
        reasons = {
            "ordinary": {"check", "replay"},
            "projected": {"planning", "traversal", "retention", "replay"},
            "prefix": {"admission", "planning", "traversal", "replay"},
            "projected-prefix": {"planning", "traversal", "retention", "replay"},
            "projected-symmetry": {"planning", "traversal", "retention", "replay"},
            "projected-classes": {"planning", "traversal", "retention", "replay"},
            EMPTY_CACHE: {"planning", "traversal", "retention", "replay"},
            INDEXED_CACHE: {"planning", "traversal", "retention", "replay"},
            PLAIN_CACHE: {"planning", "traversal", "retention", "replay"},
            CLASS_DELTA: {"planning", "traversal", "retention", "replay"},
            PLAIN_DELTA: {"planning", "traversal", "retention", "replay"},
            CLASS_PREFIX: {"planning", "traversal", "retention", "replay"},
            CLASS_MEMBERSHIP: {"planning", "traversal", "retention", "replay"},
        }[mode]
        if not isinstance(cutoff, str) or cutoff not in reasons or depth is not None:
            raise ValueError("cutoff must identify its phase and withhold any unchecked witness")
        if cutoff != "replay" and replay != 0:
            raise ValueError("search cutoff cannot claim replay work")
        if (cutoff == "planning" or (mode in PRUNED_MODES and cutoff == "admission")) and any(
            (states, edges, candidates, rejections, analysis if cutoff == "admission" else 0)
        ):
            raise ValueError("cutoff claims work from a later phase")
        if (
            mode in {"projected-symmetry", *CLASS_MODES}
            and cutoff == "planning"
            and analysis != search
        ):
            raise ValueError("planning cutoff claims non-planning work")
        return Result(
            outcome,
            cutoff,
            work,
            search,
            replay,
            analysis,
            states,
            edges,
            None,
            candidates,
            rejections,
        )
    if cutoff is not None or work is None:
        raise ValueError("definitive evidence is incomplete")
    if request.scenario == "JointPromotion":
        if outcome != "violation" or depth != 5 or replay is None or replay < 1:
            raise ValueError("JointPromotion must produce a strictly replayed five-action failure")
        if (require_named_replay or mode in CLASS_MODES or "witness_actions" in row) and (
            row.get("witness_actions") != JOINT_WITNESS
        ):
            raise ValueError("JointPromotion changed the replayed action sequence")
        return Result(
            outcome, None, work, search, replay, analysis, states, edges, 5, candidates, rejections
        )
    if outcome != "holds" or depth is not None or replay != 0:
        raise ValueError("repaired authorization must exhaust without a witness")
    if (
        mode == INDEXED_CACHE
        and request.scope == APPROVAL_SCOPE
        and (candidates, rejections) != (14, 5)
    ):
        raise ValueError("indexed cache changed the independently counted Approval bindings")
    if request.scope == INDEX_CACHE_SCOPE:
        retention = cache_limits or RetentionLimits(16_384, 1_048_576)
        verify_index_cache_control(
            row,
            cached=mode == INDEXED_CACHE,
            keys=retention.keys,
            ordinals=retention.ordinals,
        )
    if request.scope == "stress":
        if mode == "projected":
            raise ValueError("Stress projection alone cannot exhaust within its retention ceiling")
        if mode == "projected-classes" and search - (analysis or 0) < 880 * states:
            raise ValueError("Stress class traversal undercharged grounded bindings")
    if mode not in REPRESENTATIVE_MODES:
        if (states, edges) != repaired_counts(AUTHORIZATION_SCOPES[request.scope]):
            raise ValueError("labeled graph differs from independent counts")
    elif mode == "projected-symmetry":
        if (states, edges) != SYMMETRIC_GRAPHS[request.scope]:
            raise ValueError("symmetric representative graph differs from independent counts")
    elif mode in CLASS_MODES:
        expected_graph = (
            SOURCE_CONTROLS[request.scope].graph
            if request.scope in SOURCE_CONTROLS
            else repaired_class_counts(AUTHORIZATION_SCOPES[request.scope])
        )
        if (states, edges) != expected_graph:
            raise ValueError("class representative graph differs from independent counts")
    elif request.scope in CACHE_CONTROLS:
        if (states, edges) != CACHE_CONTROLS[request.scope].graph:
            raise ValueError("cache control graph differs from the independent count")
    elif states != REPRESENTATIVES[request.scope] or (
        request.scope in PHYSICAL_EDGES and edges != PHYSICAL_EDGES[request.scope]
    ):
        raise ValueError("representative graph differs from independent counts")
    return Result(
        outcome, None, work, search, replay, analysis, states, edges, None, candidates, rejections
    )


def validate_replay_boundary(
    mode: str,
    request: Request,
    completed: dict[str, object],
    stopped: dict[str, object],
    cache_limits: RetentionLimits | None,
) -> None:
    completed_request = replace(request, limit=decimal(completed.get("limit")))
    reference = validate(mode, completed_request, completed, cache_limits=cache_limits)
    cutoff = validate(mode, request, stopped, cache_limits=cache_limits)
    if (
        reference.outcome != "violation"
        or reference.work != request.limit + 1
        or reference.replay_work is None
        or cutoff
        != replace(
            reference,
            outcome="cutoff",
            cutoff="replay",
            work=request.limit,
            replay_work=reference.replay_work - 1,
            depth=None,
        )
        or completed.get("empty_cache") != stopped.get("empty_cache")
    ):
        raise ValueError("indexed cache replay cutoff disagrees with its completed witness")


def validate_membership_pair(reference: Result, candidate: Result, scope: str) -> None:
    before, after = reference.binding_candidates, candidate.binding_candidates
    if before is None or after is None:
        raise ValueError("class membership comparison lacks candidate counts")
    if (
        reference.replay_work != candidate.replay_work
        or reference.prefix_rejections != candidate.prefix_rejections
    ):
        raise ValueError("class membership changed prefix rejections or replay work")
    if scope == APPROVAL_SCOPE:
        if (before, after, reference.prefix_rejections) != (14, 14, 5):
            raise ValueError("membership indexing changed the fallback path")
        return
    level = AUTHORIZATION_SCOPES[scope]
    available = 3 * level.users * level.workspaces * candidate.states
    if candidate.outcome == "holds":
        totals = repaired_class_totals(level)
        # The reference visits every binding of the three indexed updates.
        # Each binding retained by the index generates exactly one named edge.
        if before - after != available - totals.invitation_update_edges:
            raise ValueError("class membership disagrees with the exact invitation binding count")
    elif not 1 <= before - after <= available:
        raise ValueError("class membership reduction is outside the invitation binding bounds")


def validate_delta_cache(
    cache: object,
    request: Request,
    states: int,
    edges: int,
    cutoff: object,
    *,
    traversal_work: int | None,
) -> None:
    if cache is None and cutoff == "planning":
        return
    names = ("hits", "replayed_edges", "retained_keys", "retained_ordinals", "retained_delta_words")
    if not isinstance(cache, dict) or set(cache) != set(names):
        raise ValueError("expected bounded delta-cache counters")
    hits, replayed, keys, ordinals, words = (decimal(cache[name]) for name in names)
    control = CACHE_CONTROLS.get(request.scope)
    if control is None:
        scope = AUTHORIZATION_SCOPES[request.scope]
        actions, slots = 10, 4
        bindings = scope.users * (5 * scope.workspaces + scope.channels * (scope.roles + 4))
    else:
        actions, slots, bindings = control.actions, control.slots, control.bindings_per_state
    if (
        cutoff == "planning"
        or replayed + keys > edges
        or (hits == 0 and replayed != 0)
        or hits > replayed + int(cutoff == "traversal")
        or (request.scope == "unique-guard" and (hits != 0 or keys != 0))
        or (request.scope == "inbox-safe" and cutoff is None and hits == 0)
        or hits + keys > actions * states
        or keys > 16_384
        or ordinals > min(slots * keys, 1_048_576)
        or (traversal_work is not None and traversal_work < states * bindings)
        or not 3 * keys <= words <= 262_144
        or (keys == 0 and (hits != 0 or ordinals != 0 or words != 0))
    ):
        raise ValueError("delta-cache accounting exceeds the traversal or storage bounds")


def observe_reuse(
    request: Request,
    reference: Result | None,
    command: list[Path | str],
    output: Path,
    seconds: int,
    rss_kib: int,
) -> None:
    """Retain an instrumented run separately from the primary timing samples."""
    stdout, stderr = output / "reuse.json", output / "reuse.stderr"
    measurement = run_process(command, output, stdout, stderr, seconds, rss_kib)
    (output / "reuse-process.json").write_text(json.dumps(asdict(measurement), indent=2) + "\n")
    if measurement.limit is not None:
        return
    if measurement.exit_code != 0:
        raise ValueError("transition reuse census failed; see reuse.stderr")
    row = json_object(stdout.read_bytes())
    classes = [[sort, list(members)] for sort, members in SYMMETRY_CLASSES[request.scope]]
    expected = {
        "schema": "model-workbench-lab/transition-reuse/v1",
        "revision": request.revision,
        "source_sha256": request.source_sha256,
        "scenario": request.scenario,
        "property": request.property,
        "limit": str(request.limit),
        "atom_classes": classes,
    }
    if any(row.get(key) != value for key, value in expected.items()):
        raise ValueError("transition reuse receipt differs from the campaign")
    if reference is not None and (
        row["outcome"],
        row["cutoff"],
        decimal(row["work"]),
        decimal(row["analysis_work"]),
        decimal(row["replay_work"]),
        decimal(row["states"]),
        decimal(row["named_edges"]),
    ) != (
        reference.outcome,
        reference.cutoff,
        reference.work,
        reference.analysis_work,
        reference.replay_work,
        reference.states,
        reference.edges,
    ):
        raise ValueError("transition reuse changed the projected search")


def summary(samples: list[Measurement]) -> dict[str, int | float]:
    if not samples:
        return {"completed": 0}
    wall = sorted(sample.wall_seconds for sample in samples)
    return {
        "completed": len(samples),
        "median_wall_seconds": statistics.median(wall),
        "p95_wall_seconds": wall[math.ceil(0.95 * len(wall)) - 1],
        "median_cpu_seconds": statistics.median(s.user_seconds + s.system_seconds for s in samples),
        "peak_rss_kib": max(s.peak_rss_kib for s in samples),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lab", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--scope", choices=(*AUTHORIZATION_SCOPES, *SOURCE_CONTROLS), default="medium"
    )
    parser.add_argument("--candidate", choices=CANDIDATES, default="projected")
    parser.add_argument(
        "--reference",
        choices=("ordinary", "projected", "projected-classes", CLASS_PREFIX, CLASS_MEMBERSHIP),
        default="ordinary",
    )
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--seconds", type=int)
    parser.add_argument("--work", type=int)
    parser.add_argument("--rss-mib", type=int, default=768)
    parser.add_argument("--joint", action="store_true")
    expectation = parser.add_mutually_exclusive_group()
    expectation.add_argument("--require-completion", action="store_true")
    expectation.add_argument("--require-replay-cutoff", action="store_true")
    parser.add_argument("--observe-reuse", action="store_true")
    parser.add_argument("--shared-lab", action="store_true")
    parser.add_argument("--empty-cache-limits", type=RetentionLimits.parse)
    parser.add_argument("--completed-pair", type=Path)
    args = parser.parse_args()
    if args.reference == "projected" and args.candidate not in {
        "projected-prefix",
        "projected-symmetry",
        "projected-classes",
        PLAIN_CACHE,
        PLAIN_DELTA,
    }:
        parser.error("a projected reference requires a composed candidate")
    control = SOURCE_CONTROLS.get(args.scope)
    if (args.scope in CACHE_CONTROLS) != (args.candidate in {PLAIN_CACHE, PLAIN_DELTA}) or (
        args.scope in CACHE_CONTROLS and (args.reference != "projected" or args.joint)
    ):
        parser.error("projection-only caching requires a fixed control and its projected reference")
    if args.candidate == "projected-symmetry" and args.scope not in SYMMETRY_SWAPS:
        parser.error("symmetry is qualified at Small and Medium")
    if (args.reference == "projected-classes") != (args.candidate in {EMPTY_CACHE, CLASS_DELTA}):
        parser.error("class caching requires the same projected-classes reference")
    if (args.reference == CLASS_PREFIX) != (args.candidate == CLASS_MEMBERSHIP):
        parser.error("class membership indexing requires the class prefix reference")
    if (args.reference == CLASS_MEMBERSHIP) != (args.candidate == INDEXED_CACHE):
        parser.error("indexed empty-group caching requires the class membership reference")
    cache_limits: RetentionLimits | None = args.empty_cache_limits
    if cache_limits is not None and args.candidate not in BOUNDED_CLASS_CACHES:
        parser.error("explicit retention limits require class empty-group caching")
    placement_cache = args.candidate == EMPTY_CACHE and cache_limits is not None
    if args.scope in PLACEMENT_SCOPES and (
        (args.candidate not in {CLASS_MEMBERSHIP, INDEXED_CACHE} and not placement_cache)
        or args.joint
    ):
        parser.error(
            "held-out channel placements require Repaired membership or bounded class cache"
        )
    if args.scope == APPROVAL_SCOPE and (
        args.candidate not in {CLASS_MEMBERSHIP, INDEXED_CACHE} or args.joint
    ):
        parser.error("Approval Recording is the no-index control for class membership")
    if args.scope == INDEX_CACHE_SCOPE and (args.candidate != INDEXED_CACHE or args.joint):
        parser.error("the positive index control requires the indexed empty-cache comparison")
    if args.candidate in CLASS_MODES and args.scope not in SYMMETRY_CLASSES:
        parser.error("symmetry classes have no oracle for this scope")
    if args.observe_reuse and (args.joint or args.candidate != "projected-classes"):
        parser.error("reuse observation requires the Repaired projected-classes comparison")
    if sys.platform != "linux":
        parser.error("the campaign requires Linux process accounting")
    if not re.fullmatch(r"[0-9a-f]{40}", args.revision):
        parser.error("expected a full Workbench revision")
    if args.joint and args.scope not in {"tiny", "small"}:
        parser.error("the replay control is qualified at Tiny and Small")
    if args.require_replay_cutoff and (not args.joint or cache_limits is None):
        parser.error("the replay cutoff control requires an explicit JointPromotion cache profile")
    check_boundary = args.require_replay_cutoff and args.candidate == INDEXED_CACHE
    if check_boundary != (args.completed_pair is not None):
        parser.error("indexed replay cutoff qualification requires its exact completed pair")
    seconds, work = RESOURCE_TARGETS[args.scope] if control is None else (10, 500_000_000)
    seconds = args.seconds if args.seconds is not None else seconds
    work = args.work if args.work is not None else work
    if not 1 <= args.repeat <= 100 or min(seconds, work, args.rss_mib) < 1:
        parser.error("set positive limits and between 1 and 100 pairs")
    lab = args.lab.resolve(strict=True)
    checkout = Path(__file__).resolve().parents[2]
    product = frozen_product_source(args.revision, checkout)
    binary = identity(lab, args.revision, product, shared_lab=args.shared_lab)
    cpu = min(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {cpu})
    output = args.output.resolve()
    output.mkdir()
    model = output / "authorization.model"
    if control is None:
        source = source_for(AUTHORIZATION_SCOPES[args.scope]).encode("utf-8")
        scenario, property_name = (
            ("JointPromotion", "NoUnexpectedAdmin")
            if args.joint
            else ("Repaired", "AuthorizationSafe")
        )
    else:
        source = subprocess.check_output(
            ["git", "show", f"{args.revision}:{control.model}"],
            cwd=checkout,
            timeout=10,
        )
        scenario, property_name = control.scenario, control.property
    model.write_bytes(source)
    request = Request(
        args.revision, hashlib.sha256(source).hexdigest(), args.scope, scenario, property_name, work
    )
    (output / "campaign.json").write_text(
        json.dumps(
            {
                "request": asdict(request),
                "binary": binary,
                "cpu": cpu,
                "pairs": args.repeat,
                "seconds": seconds,
                "rss_kib": args.rss_mib * 1024,
                **({"empty_cache_limits": cache_limits.receipt()} if cache_limits else {}),
            },
            indent=2,
        )
        + "\n"
    )
    modes = (args.reference, args.candidate)
    symmetry_args = {
        "projected-symmetry": SYMMETRY_SWAPS.get(args.scope, ()),
        "projected-classes": tuple(
            f"{sort}:{','.join(members)}" for sort, members in SYMMETRY_CLASSES.get(args.scope, ())
        ),
    }
    for mode in CLASS_MODES:
        symmetry_args[mode] = symmetry_args["projected-classes"]
    observed: dict[str, Result] = {}
    cache_observed: object = None
    completed: dict[str, list[Measurement]] = {mode: [] for mode in modes}
    cutoffs: dict[str, Counter[str]] = {mode: Counter() for mode in modes}
    with (output / "trials.jsonl").open("x", encoding="utf-8") as index:
        for trial in range(args.repeat):
            for mode in modes if trial % 2 == 0 else reversed(modes):
                prefix = f"{trial:03d}-{mode}"
                stdout, stderr = output / f"{prefix}.json", output / f"{prefix}.stderr"
                retention_flags = (
                    [f"--empty-cache-limits={cache_limits.keys},{cache_limits.ordinals}"]
                    if mode in BOUNDED_CLASS_CACHES and cache_limits is not None
                    else []
                )
                trial_metrics = run_process(
                    [
                        lab,
                        "projection",
                        mode,
                        model,
                        scenario,
                        property_name,
                        str(work),
                        *symmetry_args.get(mode, ()),
                        *retention_flags,
                    ],
                    output,
                    stdout,
                    stderr,
                    seconds,
                    args.rss_mib * 1024,
                )
                index.write(
                    json.dumps(
                        {
                            "pair": trial,
                            "mode": mode,
                            "stdout": stdout.name,
                            "stderr": stderr.name,
                            "measurement": asdict(trial_metrics),
                        }
                    )
                    + "\n"
                )
                index.flush()
                if trial_metrics.limit is not None:
                    cutoffs[mode][trial_metrics.limit] += 1
                    continue
                if trial_metrics.exit_code != 0:
                    raise ValueError(f"{prefix} failed; see {stderr.name}")
                raw = json_object(stdout.read_text())
                report = validate(
                    mode,
                    request,
                    raw,
                    require_named_replay=args.candidate in CLASS_MODES,
                    cache_limits=cache_limits if mode in BOUNDED_CLASS_CACHES else None,
                )
                if (
                    args.candidate == INDEXED_CACHE
                    and report.outcome == "holds"
                    and request.scope != INDEX_CACHE_SCOPE
                ):
                    # The generated templates index revoke, accept and remove.
                    # Approval Recording has two actions and neither can index.
                    approval = request.scope == APPROVAL_SCOPE
                    verify_indexed_pair_activity(
                        raw,
                        states=report.states,
                        indexed_actions=0 if approval else 3,
                        actions=2 if approval else 10,
                        cached=mode == INDEXED_CACHE,
                    )
                if args.completed_pair is not None:
                    completed_report = json_object(
                        (args.completed_pair / f"000-{mode}.json").read_bytes()
                    )
                    validate_replay_boundary(
                        mode,
                        request,
                        completed_report,
                        raw,
                        cache_limits if mode in BOUNDED_CLASS_CACHES else None,
                    )
                if mode in CACHE_MODES | DELTA_MODES:
                    field = "delta_cache" if mode in DELTA_MODES else "empty_cache"
                    if mode in observed and cache_observed != raw[field]:
                        raise ValueError("cache accounting was not deterministic across repeats")
                    cache_observed = raw[field]
                prior = observed.setdefault(mode, report)
                if report != prior:
                    raise ValueError(f"{mode} was not deterministic under equal work limits")
                if report.cutoff is not None:
                    cutoffs[mode][f"native:{report.cutoff}"] += 1
                else:
                    completed[mode].append(trial_metrics)
    same_count_basis = args.candidate in {"prefix", CLASS_MEMBERSHIP} or (
        args.candidate == "projected-prefix" and args.reference == "projected"
    )
    if same_count_basis and all(
        mode in observed and observed[mode].cutoff is None for mode in modes
    ):
        reference, candidate = (observed[mode] for mode in modes)
        if (reference.outcome, reference.states, reference.edges, reference.depth) != (
            candidate.outcome,
            candidate.states,
            candidate.edges,
            candidate.depth,
        ):
            raise ValueError("ordered binding pruning changed the traversal")
        if args.candidate == CLASS_MEMBERSHIP:
            validate_membership_pair(reference, candidate, args.scope)
    if (
        args.candidate in CACHE_MODES | DELTA_MODES
        and all(mode in observed for mode in modes)
        and observed[args.reference] != observed[args.candidate]
    ):
        raise ValueError("cached transition groups changed the certified traversal")
    if args.observe_reuse:
        observe_reuse(
            request,
            observed.get(args.candidate),
            [
                lab,
                "transition-reuse",
                model,
                scenario,
                property_name,
                str(work),
                *symmetry_args["projected-classes"],
            ],
            output,
            seconds,
            args.rss_mib * 1024,
        )
    if sha256(lab) != binary["binary_sha256"]:
        raise ValueError("the lab binary changed during measurement")
    totals = {
        mode: {**summary(measurements), "cutoffs": dict(cutoffs[mode])}
        for mode, measurements in completed.items()
    }
    (output / "summary.json").write_text(json.dumps(totals, indent=2) + "\n")
    if args.require_completion and any(len(rows) != args.repeat for rows in completed.values()):
        raise SystemExit("some safety checks did not finish; see raw trial receipts")
    if args.require_replay_cutoff and any(
        cutoffs[mode] != {"native:replay": args.repeat} for mode in modes
    ):
        raise SystemExit("the paired checks did not both stop during replay")


if __name__ == "__main__":
    main()

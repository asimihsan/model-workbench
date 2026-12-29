# SPDX-License-Identifier: MPL-2.0
"""Independent negative controls for projecting ordered authorization states."""

import unittest
from collections import deque
from collections.abc import Iterator
from dataclasses import dataclass, replace
from itertools import permutations, product

from generate import LEVELS, Scope, near_small
from repaired_counts import Phase, repaired_class_totals, repaired_counts

type Identity = tuple[int, int]
type Ticket = tuple[int, int, Phase]
type Grant = tuple[int, int, int]
type Call = tuple[str, tuple[int, ...]]


@dataclass(frozen=True)
class State:
    tickets: tuple[Ticket, ...] = ()
    grants: tuple[Grant, ...] = ()
    delegated: Identity | None = None
    reviewed: Identity | None = None

    @property
    def violates(self) -> bool:
        return any(role == 1 for _, _, role in self.grants)


def successors(state: State, scope: Scope, *, joint: bool) -> Iterator[tuple[Call, State]]:
    """Enumerate concrete successors for the two policies, in declaration order."""
    ticket_keys = set(product(range(1, scope.users), range(scope.workspaces)))
    occupied = {(user, workspace) for user, workspace, _ in state.tickets}
    if len(state.tickets) < 2:
        for user, workspace in sorted(ticket_keys - occupied):
            yield (
                ("issue", (user, workspace)),
                replace(
                    state,
                    tickets=(*state.tickets, (user, workspace, Phase.PENDING)),
                ),
            )
    for label, before, after in (
        ("revoke", Phase.PENDING, Phase.REVOKED),
        ("accept", Phase.PENDING, Phase.MEMBER),
        ("remove", Phase.MEMBER, Phase.REMOVED),
    ):
        for ticket in sorted(state.tickets, key=lambda ticket: ticket[:2]):
            user, workspace, phase = ticket
            if phase == before:
                remaining = tuple(other for other in state.tickets if other != ticket)
                yield (
                    (label, (user, workspace)),
                    replace(state, tickets=(*remaining, (user, workspace, after))),
                )
    members = {
        (user, workspace) for user, workspace, phase in state.tickets if phase is Phase.MEMBER
    }
    active = [
        (user, channel)
        for user, channel in product(range(1, scope.users), range(scope.channels))
        if (user, scope.home(channel)) in members
    ]
    if len(state.grants) < 2:
        for user, channel in active:
            for role in range(scope.roles):
                grant = (user, channel, role)
                if role != 1 and grant not in state.grants:
                    yield ("grantOrdinary", grant), replace(state, grants=(*state.grants, grant))
    if state.delegated is None:
        for args in active:
            yield ("delegate", args), replace(state, delegated=args)
    if state.reviewed is None:
        for args in active:
            yield ("review", args), replace(state, reviewed=args)
    if joint and len(state.grants) < 2:
        for user, channel in active:
            grant = (user, channel, 1)
            if state.delegated == state.reviewed == (user, channel) and grant not in state.grants:
                yield ("promote", (user, channel)), replace(state, grants=(*state.grants, grant))


@dataclass(frozen=True)
class Search:
    representatives: int
    generated_edges: int
    shortest_failure: tuple[Call, ...] | None


def walk(
    scope: Scope, *, joint: bool, drop_delegate: bool = False, drop_review: bool = False
) -> Search:
    """Keep concrete parents, and inject faulty admission only in this test oracle."""
    initial = State()

    def key(state: State) -> State:
        return replace(
            state,
            delegated=None if drop_delegate else state.delegated,
            reviewed=None if drop_review else state.reviewed,
        )

    queue = deque([initial])
    admitted = {key(initial)}
    parents: dict[State, tuple[State, Call]] = {}
    generated = 0
    while queue:
        source = queue.popleft()
        for call, target in successors(source, scope, joint=joint):
            generated += 1
            signature = key(target)
            if signature in admitted:
                continue
            admitted.add(signature)
            parents[target] = source, call
            if target.violates:
                path = []
                while target != initial:
                    target, step = parents[target]
                    path.append(step)
                return Search(len(admitted), generated, tuple(reversed(path)))
            queue.append(target)
    return Search(len(admitted), generated, None)


def walk_repaired_classes(scope: Scope) -> tuple[int, int, int]:
    """Explore concrete representatives and mark every equivalent projected state."""
    users = range(2, scope.users)
    roles = (0, *range(2, scope.roles))
    renamings = tuple(
        ((0, 1, *mapped_users), dict(zip(roles, mapped_roles, strict=True)))
        for mapped_users, mapped_roles in product(permutations(users), permutations(roles))
    )
    initial = State()
    queue = deque([initial])
    admitted = {initial}
    representatives, edges, indexed_edges = 1, 0, 0
    while queue:
        source = queue.popleft()
        for (action, _), target in successors(source, scope, joint=False):
            edges += 1
            if action in {"revoke", "accept", "remove"}:
                indexed_edges += 1
            if target.violates:
                raise AssertionError("Repaired admitted an administrator grant")
            key = State(tickets=target.tickets, grants=target.grants)
            if key in admitted:
                continue
            representatives += 1
            queue.append(target)
            for user_ids, role_ids in renamings:
                admitted.add(
                    State(
                        tickets=tuple(
                            (user_ids[user], workspace, phase)
                            for user, workspace, phase in target.tickets
                        ),
                        grants=tuple(
                            (user_ids[user], channel, role_ids[role])
                            for user, channel, role in target.grants
                        ),
                    )
                )
    return representatives, edges, indexed_edges


class ProjectionControls(unittest.TestCase):
    def test_joint_promotion_has_a_shortest_violation(self) -> None:
        witness = walk(LEVELS["small"], joint=True).shortest_failure
        self.assertEqual(
            witness,
            (
                ("issue", (1, 0)),
                ("accept", (1, 0)),
                ("delegate", (1, 0)),
                ("review", (1, 0)),
                ("promote", (1, 0)),
            ),
        )

    def test_each_forced_omission_falsely_exhausts_joint_promotion(self) -> None:
        for delegate, review, states, edges in (
            (True, False, 10_533, 36_608),
            (False, True, 10_533, 36_608),
            (True, True, 2_937, 12_772),
        ):
            with self.subTest(drop_delegate=delegate, drop_review=review):
                self.assertEqual(
                    walk(LEVELS["small"], joint=True, drop_delegate=delegate, drop_review=review),
                    Search(states, edges, None),
                )

    def test_repaired_policy_reaches_expected_representatives(self) -> None:
        for level, states, edges in (("tiny", 13, 32), ("small", 2_937, 12_772)):
            with self.subTest(scope=level):
                self.assertEqual(
                    walk(LEVELS[level], joint=False, drop_delegate=True, drop_review=True),
                    Search(states, edges, None),
                )

    def test_ordinary_repaired_counts_match_independent_combinatorial_counts(self) -> None:
        for level in ("tiny", "small"):
            with self.subTest(scope=level):
                scope = LEVELS[level]
                states, edges = repaired_counts(scope)
                self.assertEqual(walk(scope, joint=False), Search(states, edges, None))

    def test_repaired_classes_agree_on_held_out_channel_placements(self) -> None:
        scopes = near_small()
        for name in ("small-plus-workspaces-fixed-homes", "small-plus-workspaces-spread-homes"):
            with self.subTest(scope=name):
                scope = scopes[name]
                self.assert_class_totals(scope)

    def test_repaired_classes_agree_with_both_nontrivial_renamings(self) -> None:
        scope = near_small()["small-plus-users"]
        self.assert_class_totals(scope)

    def assert_class_totals(self, scope: Scope) -> None:
        totals = repaired_class_totals(scope)
        self.assertEqual(
            (totals.states, totals.edges, totals.invitation_update_edges),
            walk_repaired_classes(scope),
        )

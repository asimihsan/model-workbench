# SPDX-License-Identifier: MPL-2.0
"""Count the repaired graph from ordered ticket patterns using the two-entry stores."""

from dataclasses import dataclass
from enum import Enum, auto
from itertools import permutations, product
from math import perm

from generate import Scope


class Phase(Enum):
    PENDING = auto()
    REVOKED = auto()
    MEMBER = auto()
    REMOVED = auto()


def repaired_counts(scope: Scope) -> tuple[int, int]:
    """Return reachable states and named edges for the generated Repaired policy."""
    # Each non-owner has one ticket key per workspace. Repeated capacities
    # still represent distinct keys, even if those workspaces have no channels.
    channels = tuple(
        sum(scope.home(channel) == workspace for channel in range(scope.channels))
        for workspace in range(scope.workspaces)
    )
    capacity_by_key = channels * (scope.users - 1)
    ordinary_roles = scope.roles - 1
    states = edges = 0
    for length in range(3):
        issue_calls = len(capacity_by_key) - length if length < 2 else 0
        for keys in permutations(range(len(capacity_by_key)), length):
            for phases in product(Phase, repeat=length):
                historical, active = 0, 0
                for key, phase in zip(keys, phases, strict=True):
                    if phase in (Phase.MEMBER, Phase.REMOVED):
                        historical += capacity_by_key[key]
                    if phase == Phase.MEMBER:
                        active += capacity_by_key[key]

                possible_grants = ordinary_roles * historical
                # Empty, one grant, or two distinct grants in either order.
                grant_sequences = 1 + possible_grants**2
                if phases == (Phase.REMOVED, Phase.MEMBER):
                    # Accept and remove both move the ticket to the end. The
                    # active member was accepted after the removal, ruling out
                    # pairs with their grant preceding a removed member's grant.
                    grant_sequences -= ordinary_roles**2 * (
                        capacity_by_key[keys[0]] * capacity_by_key[keys[1]]
                    )

                endorsements = historical + 1
                combinations = endorsements**2 * grant_sequences
                decisions = (
                    issue_calls + 2 * phases.count(Phase.PENDING) + phases.count(Phase.MEMBER)
                )
                states += combinations
                edges += decisions * combinations
                # Empty and singleton grant sequences can accept grants. A
                # singleton disallows adding its own grant again.
                edges += endorsements**2 * possible_grants * ordinary_roles * active
                # Either empty endorsement slot can record a current member.
                edges += 2 * active * endorsements * grant_sequences
    return states, edges


@dataclass(frozen=True)
class RepairedClassTotals:
    states: int
    edges: int
    invitation_update_edges: int


def repaired_class_counts(scope: Scope) -> tuple[int, int]:
    totals = repaired_class_totals(scope)
    return totals.states, totals.edges


def repaired_class_totals(scope: Scope) -> RepairedClassTotals:
    """Count class representatives, including edges of the three indexed actions."""
    by_workspace = [
        sum(scope.home(channel) == workspace for channel in range(scope.channels))
        for workspace in range(scope.workspaces)
    ]
    keys = tuple(product(range(1, scope.users), range(scope.workspaces)))
    movable_users = scope.users - 2
    ordinary_roles = scope.roles - 1
    # Weight each labeled invitation list by the inverse size of its orbit.
    # Every list holds at most two distinct users, so all orbit sizes divide
    # this scale. All grant users already appear in their invitation list.
    scale = perm(movable_users, min(movable_users, 2))
    states = edges = invitation_update_edges = 0
    for length in range(3):
        issue_calls = len(keys) - length if length < 2 else 0
        for entries in permutations(keys, length):
            movable = len({user for user, _ in entries if user != 1})
            weight = scale // perm(movable_users, movable)
            capacities = [by_workspace[workspace] for _, workspace in entries]
            for phases in product(Phase, repeat=length):
                historical = sum(
                    capacity
                    for capacity, phase in zip(capacities, phases, strict=True)
                    if phase in (Phase.MEMBER, Phase.REMOVED)
                )
                active = sum(
                    capacity
                    for capacity, phase in zip(capacities, phases, strict=True)
                    if phase == Phase.MEMBER
                )
                # A phase change moves its ticket to the tail. In this order
                # the second invitation's grant cannot precede the first's.
                forbidden = (
                    capacities[0] * capacities[1] if phases == (Phase.REMOVED, Phase.MEMBER) else 0
                )
                # Roles quotient by equality pattern: no grant, one grant,
                # an ordered pair with the same role, or with distinct roles.
                grant_orbits = 1 + historical + historical * (historical - 1) - forbidden
                if ordinary_roles > 1:
                    grant_orbits += historical**2 - forbidden
                updates = 2 * phases.count(Phase.PENDING) + phases.count(Phase.MEMBER)
                decisions = issue_calls + updates
                invitation_update_edges += weight * updates * grant_orbits
                # In the projected engine, delegate and review are named
                # stutters from the empty representative endorsement slots.
                edges += weight * (decisions + 2 * active) * grant_orbits
                # Only empty and singleton grants admit a grant action. A
                # current member with a singleton may not re-add that grant.
                edges += weight * (ordinary_roles * active * (historical + 1) - active)
                states += weight * grant_orbits
    if any(count % scale for count in (states, edges, invitation_update_edges)):
        raise ValueError("projected authorization counts do not partition into whole orbits")
    return RepairedClassTotals(states // scale, edges // scale, invitation_update_edges // scale)

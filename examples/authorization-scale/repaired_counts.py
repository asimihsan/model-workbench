# SPDX-License-Identifier: MPL-2.0
"""Count the repaired graph from ordered ticket patterns using the two-entry stores."""

from enum import Enum, auto
from itertools import permutations, product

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
        sum(channel % scope.workspaces == workspace for channel in range(scope.channels))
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

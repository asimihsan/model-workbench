"""Independent finite graph for compaction, repair and replacement."""

from collections import deque
from collections.abc import Iterator

ABSENT, ORIGINAL, DELETED, REPLACEMENT = range(4)
State = tuple[int, int, int]
INITIAL: State = (ORIGINAL, ORIGINAL, ORIGINAL)


def moves(state: State, wait: bool) -> Iterator[tuple[str, State]]:
    primary, follower, committed = state
    if committed == ORIGINAL:
        yield "deleteKey", (DELETED, follower, DELETED)
    if committed == DELETED:
        yield "publishReplacement", (REPLACEMENT, follower, REPLACEMENT)
    if primary > follower:
        yield "replicate", (primary, primary, committed)
    if primary == DELETED and (not wait or follower >= DELETED):
        yield "compact", (ABSENT, follower, committed)
    if follower > primary:
        yield "repair", (follower, follower, committed)


def shortest_paths(wait: bool) -> dict[State, tuple[str, ...]]:
    paths: dict[State, tuple[str, ...]] = {INITIAL: ()}
    pending = deque([INITIAL])
    while pending:
        source = pending.popleft()
        for action, target in moves(source, wait):
            if target not in paths:
                paths[target] = (*paths[source], action)
                pending.append(target)
    return paths


def verify() -> None:
    unsafe, safe = (shortest_paths(wait) for wait in (False, True))
    failure = (ORIGINAL, ORIGINAL, DELETED)

    def violates(state: State) -> bool:
        return state[2] == DELETED and state[0] == ORIGINAL

    assert [state for state in unsafe if violates(state)] == [failure]
    assert unsafe[failure] == ("deleteKey", "compact", "repair")
    assert not any(map(violates, safe))
    assert [
        (len(g), sum(len(list(moves(state, w))) for state in g))
        for w, g in [(False, unsafe), (True, safe)]
    ] == [(9, 13), (7, 9)]
    for wait, states in [(False, unsafe), (True, safe)]:
        assert (REPLACEMENT, REPLACEMENT, REPLACEMENT) in states
        for state in states:
            primary, follower, committed = state
            assert primary <= committed and follower <= committed
            for action, target in moves(state, wait):
                next_primary, next_follower, next_committed = target
                assert follower <= next_follower
                assert committed <= next_committed
                if action == "compact":
                    assert next_primary == ABSENT
                    assert next_follower == follower and next_committed == committed
                    if wait:
                        assert next_follower == DELETED
                        assert dict(moves(target, wait))["repair"][0] == DELETED
            if state[2] == REPLACEMENT:
                assert state[0] == REPLACEMENT
                assert all(target[0] == REPLACEMENT for _, target in moves(state, wait))
            if state[2] == DELETED:
                replacement = dict(moves(state, wait))["publishReplacement"]
                assert replacement[0] == REPLACEMENT
                assert "repair" not in dict(moves(replacement, wait))
                if replacement[1] != REPLACEMENT:
                    assert dict(moves(replacement, wait))["replicate"] == (
                        REPLACEMENT,
                        REPLACEMENT,
                        REPLACEMENT,
                    )
    after_delete = dict(moves(INITIAL, True))["deleteKey"]
    assert "compact" not in dict(moves(after_delete, True))
    after_ack = dict(moves(after_delete, True))["replicate"]
    replaced_with_stale_tombstone = dict(moves(after_ack, True))["publishReplacement"]
    assert replaced_with_stale_tombstone == (REPLACEMENT, DELETED, REPLACEMENT)
    assert "repair" not in dict(moves(replaced_with_stale_tombstone, True))
    after_compact = dict(moves(after_ack, True))["compact"]
    assert after_compact[0] == ABSENT
    assert dict(moves(after_compact, True))["repair"] == (DELETED, DELETED, DELETED)
    print(
        f"Tombstone repair oracle checked {len(unsafe)} local and {len(safe)} acknowledged states"
    )


if __name__ == "__main__":
    verify()

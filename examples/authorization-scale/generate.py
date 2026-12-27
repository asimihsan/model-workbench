"""Generate public bounded authorization scopes without reading private models."""

import argparse
from dataclasses import dataclass, replace
from pathlib import Path

TEMPLATE = Path(__file__).with_name("workspace.model.in")


@dataclass(frozen=True)
class Scope:
    users: int
    workspaces: int
    channels: int
    roles: int


LEVELS = {
    "tiny": Scope(2, 1, 2, 2),
    "small": Scope(3, 2, 3, 3),
    "medium": Scope(4, 3, 4, 4),
    "large": Scope(6, 4, 6, 4),
    "stress": Scope(8, 6, 8, 6),
}


def axes() -> dict[str, Scope]:
    tiny = LEVELS["tiny"]
    furthest = LEVELS["stress"]
    return {
        f"{axis}-{count}": replace(tiny, **{axis: count})
        for axis in ("users", "workspaces", "channels", "roles")
        for count in range(getattr(tiny, axis) + 1, getattr(furthest, axis) + 1)
    }


def source_for(scope: Scope) -> str:
    floor, ceiling = LEVELS["tiny"], LEVELS["stress"]
    for name in ("users", "workspaces", "channels", "roles"):
        if not getattr(floor, name) <= getattr(scope, name) <= getattr(ceiling, name):
            raise ValueError(f"{name} outside the public benchmark ladder")
    replacements = {
        "USERS": ", ".join(f"U{i}" for i in range(scope.users)),
        "WORKSPACES": ", ".join(f"space{i}" for i in range(scope.workspaces)),
        "CHANNELS": ", ".join(f"channel{i}" for i in range(scope.channels)),
        "HOME": ", ".join(
            f"channel{i}: space{i % scope.workspaces}" for i in range(scope.channels)
        ),
        "EXTRA_ROLES": "".join(f", Role{i}" for i in range(2, scope.roles)),
        "CROSS_VERDICT": "violation" if scope.workspaces >= 2 else "holds",
    }
    source = TEMPLATE.read_text(encoding="utf-8")
    for token, value in replacements.items():
        marker = f"@@{token}@@"
        if source.count(marker) != 1:
            raise ValueError(f"Expected one template marker for {token}")
        source = source.replace(marker, value)
    return source


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    cases = LEVELS | axes()
    parser.add_argument("case", choices=cases)
    args = parser.parse_args()
    print(source_for(cases[args.case]), end="")


if __name__ == "__main__":
    main()

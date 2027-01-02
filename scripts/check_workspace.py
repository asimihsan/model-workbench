"""Validate the deliberately narrow normal-dependency graph from Cargo metadata."""

import json
import sys
from collections.abc import Mapping
from typing import TypedDict


class Dependency(TypedDict):
    name: str
    kind: str | None


class Package(TypedDict):
    name: str
    dependencies: list[Dependency]


class Metadata(TypedDict):
    packages: list[Package]


def validate(metadata: Metadata) -> None:
    """Reject unexpected members/edges without constraining third-party UI dependencies."""
    facade = "model-workbench"
    core, syntax, cli, wasm, lab, web, protocol, conformance = (
        f"{facade}-{name}"
        for name in ("core", "syntax", "cli", "wasm", "lab", "web", "protocol", "conformance")
    )
    edges: Mapping[str, set[str]] = {
        core: set(),
        syntax: set(),
        protocol: set(),
        conformance: set(),
        facade: {core, syntax, protocol},
        cli: {facade, protocol},
        wasm: {facade},
        lab: {facade},
        web: {protocol},
        f"{facade}-mcp": {facade, protocol},
    }
    packages = {package["name"]: package for package in metadata["packages"]}
    if packages.keys() != edges.keys():
        raise ValueError(f"unexpected workspace crates: {sorted(packages)}")
    for name, package in packages.items():
        normal = {dep["name"] for dep in package["dependencies"] if dep["kind"] is None}
        if normal & packages.keys() != edges[name]:
            raise ValueError(f"unexpected workspace dependencies for {name}: {sorted(normal)}")
        if name == conformance and normal:
            raise ValueError(f"unexpected conformance dependencies: {sorted(normal)}")
        if name == core and normal != {"constraint-solver-finite-search"}:
            raise ValueError(f"unexpected core dependencies: {sorted(normal)}")


def main() -> None:
    metadata: Metadata = json.load(sys.stdin)
    try:
        validate(metadata)
    except ValueError as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main()

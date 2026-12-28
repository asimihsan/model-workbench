"""Contracts shared by the structural comparison and its fixture generators."""

from collections.abc import Collection, Mapping, Sequence
from pathlib import Path
from typing import Protocol


class ModelChecker(Protocol):
    def __call__(
        self,
        probe: Path,
        path: Path,
        admissible: Collection[object],
        matching: Collection[object],
        *,
        universal: bool = False,
        exact_counts: bool = False,
        scenario: str = "S",
        property_name: str = "AllRouted",
    ) -> tuple[bool, bool]: ...


class AlloyRunner(Protocol):
    def __call__(
        self,
        directory: Path,
        name: str,
        definitions: Sequence[str],
        expected: Mapping[str, bool],
    ) -> None: ...

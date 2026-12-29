"""Shared plain-text teaching metadata carried by the version-one example catalog."""

from typing import Literal, TypedDict


class Explanation(TypedDict):
    name: str
    explanation: str


class Reference(TypedDict):
    title: str
    url: str
    context: str


class Outcomes(TypedDict):
    exhausted: str
    found: str
    cutoff: str


class Guide(TypedDict):
    purpose: str
    state: list[str]
    actions: list[str]
    assumptions: list[str]
    scenarios: list[Explanation]
    properties: list[Explanation]
    outcomes: Outcomes
    nonclaims: list[str]
    references: list[Reference]


class Example(TypedDict):
    id: str
    expected_outcome: Literal["holds", "violation", "instance_found", "found"]
    title: str
    source: str
    scenario: str
    property: str
    description: str
    guide: Guide


class Catalog(TypedDict):
    version: int
    examples: list[Example]

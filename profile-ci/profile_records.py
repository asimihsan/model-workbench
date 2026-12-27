"""Typed workload configuration and the public parts of a profile receipt."""

from dataclasses import dataclass
from typing import TypedDict


@dataclass(frozen=True)
class WorkloadSpec:
    repository_id: str
    binary_name: str
    workload_id: str
    work_units: int
    stdout_sha256: str
    functions: dict[str, str]
    required_label: str


class ReceiptIdentity(TypedDict):
    repository_id: str
    source_sha: str
    workflow_sha: str
    run_id: str
    attempt: str


class NativeSample(TypedDict):
    user_cpu_s: float
    system_cpu_s: float
    elapsed_s: float
    peak_rss_kib: int

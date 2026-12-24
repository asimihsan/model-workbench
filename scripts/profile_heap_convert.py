"""Convert raw jemalloc dumps after target exit, using its recorded Linux mappings.

The sampling correction follows jemalloc jeprof AdjustSamples (also used by
pprof_util 0.8.2). Each estimated sample is truncated to integer bytes, matching
that converter. The small protobuf writer emits only documented pprof fields:
https://github.com/google/pprof/blob/main/proto/profile.proto . No symbolizer is
loaded into the process whose heap is being measured.
"""

from __future__ import annotations

import gzip
import hashlib
import json
import math
import re
import subprocess
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Mapping:
    start: int
    end: int
    offset: int
    path: str
    permissions: str = ""


def parse_dump(text: str) -> tuple[int, list[tuple[list[int], int]], list[Mapping]]:
    lines = text.splitlines()
    if not lines or not re.fullmatch(r"heap_v2/[1-9][0-9]*", lines[0]):
        raise ValueError("Invalid jemalloc heap_v2 sampling header")
    rate = int(lines[0].split("/")[1])
    samples: list[tuple[list[int], int]] = []
    mappings: list[Mapping] = []
    stack: list[int] | None = None
    in_maps = False
    for line in lines[1:]:
        if line == "MAPPED_LIBRARIES:":
            in_maps = True
        elif in_maps:
            match = re.fullmatch(
                r"([0-9a-f]+)-([0-9a-f]+)\s+(\S+)\s+([0-9a-f]+)\s+\S+\s+\d+\s*(.*)",
                line,
            )
            if match:
                start, end, permissions, offset, path = match.groups()
                mappings.append(
                    Mapping(int(start, 16), int(end, 16), int(offset, 16), path, permissions)
                )
        elif line.startswith("@ "):
            if stack is not None:
                raise ValueError("Stack lacks sampled allocation totals")
            stack = [int(address, 16) for address in line.split()[1:]]
        elif line.lstrip().startswith("t*:") and stack is not None:
            parts = line.split()
            objects, size = int(parts[1].rstrip(":")), int(parts[2])
            if objects > 0 and size > 0:
                weight = size / -math.expm1(-(size / objects) / rate)
                if not math.isfinite(weight) or weight > 2**63 - 1:
                    raise ValueError("Invalid sampled heap weight")
                samples.append(([max(address - 1, 0) for address in stack], int(weight)))
            stack = None
    if stack is not None or not mappings:
        raise ValueError("Incomplete raw heap dump or missing target mappings")
    return rate, samples, mappings


def varint(value: int) -> bytes:
    if value < 0:
        raise ValueError("Negative protobuf integer")
    out = bytearray()
    while value > 127:
        out.append((value & 127) | 128)
        value >>= 7
    out.append(value)
    return bytes(out)


def integer(field: int, value: int) -> bytes:
    return varint(field << 3) + varint(value)


def message(field: int, value: bytes) -> bytes:
    return varint((field << 3) | 2) + varint(len(value)) + value


def resolve(binary: Path, addresses: dict[int, int]) -> dict[int, str]:
    """Resolve only captured target addresses; never use converter ASLR mappings."""
    if not addresses:
        return {}
    result = subprocess.run(
        ["addr2line", "-f", "-C", "-e", str(binary)],
        input="".join(f"{virtual:x}\n" for virtual in addresses.values()),
        capture_output=True,
        text=True,
        check=True,
        timeout=60,
    )
    lines = result.stdout.splitlines()
    if len(lines) != 2 * len(addresses):
        raise ValueError("addr2line returned an incomplete address table")
    return {
        address: lines[2 * index]
        for index, address in enumerate(addresses)
        if lines[2 * index] != "??"
    }


def target_addresses(
    binary: Path, mappings: list[Mapping], executable: str, addresses: list[int]
) -> dict[int, int]:
    # ELF LOAD virtual addresses need not equal file offsets. Match the recorded
    # mapping to its ELF segment instead of assuming a zero ASLR/image slide.
    elf = subprocess.check_output(["readelf", "-lW", str(binary)], text=True, timeout=10)
    segments = []
    for line in elf.splitlines():
        parts = line.split()
        if parts and parts[0] == "LOAD":
            offset, virtual, size = int(parts[1], 16), int(parts[2], 16), int(parts[4], 16)
            flags = "".join(parts[6:-1])
            alignment = max(int(parts[-1], 16), 1)
            segments.append((offset, virtual, size, flags, alignment))
    resolved = {}
    load_bias: int | None = None
    for address in addresses:
        owner = next((m for m in mappings if m.start <= address < m.end), None)
        if owner is None or owner.path != executable:
            continue
        # Use the sampled PC's file byte, not the mapping's rounded page offset.
        # LLD can place several LOAD segments in the same file page while their
        # virtual pages differ. Mapping permissions disambiguate executable
        # aliases, and every translated target frame must share one image bias.
        file_address = owner.offset + address - owner.start
        candidates = []
        for offset, virtual, size, flags, alignment in segments:
            if not offset <= file_address < offset + size:
                continue
            if "x" in owner.permissions and "E" not in flags:
                continue
            translated = virtual + file_address - offset
            bias = address - translated
            if bias % alignment or (load_bias is not None and bias != load_bias):
                continue
            candidates.append((translated, bias))
        if len(candidates) != 1:
            raise ValueError("Captured executable mapping lacks a unique ELF LOAD segment")
        resolved[address], load_bias = candidates[0]
    return resolved


def encode(
    samples: list[tuple[list[int], int]],
    mappings: list[Mapping],
    names: dict[int, str],
    build_id: str,
    executable: str,
) -> bytes:
    strings = {"": 0}

    def string(value: str) -> int:
        return strings.setdefault(value, len(strings))

    out = message(1, integer(1, string("inuse_space")) + integer(2, string("bytes")))
    addresses = sorted({address for stack, _ in samples for address in stack})
    location_ids = {address: index for index, address in enumerate(addresses, 1)}
    functions: dict[str, int] = {}
    for stack, weight in samples:
        sample = b"".join(integer(1, location_ids[address]) for address in stack)
        out += message(2, sample + integer(2, weight))
    for index, mapping in enumerate(mappings, 1):
        fields = integer(1, index) + integer(2, mapping.start) + integer(3, mapping.end)
        fields += integer(4, mapping.offset) + integer(5, string(mapping.path))
        if mapping.path == executable:
            fields += integer(6, string(build_id)) + integer(7, 1)
        out += message(3, fields)
    for address, index in location_ids.items():
        owner = next((i for i, m in enumerate(mappings, 1) if m.start <= address < m.end), 0)
        fields = integer(1, index) + integer(2, owner) + integer(3, address)
        name = names.get(address)
        if name:
            function = functions.setdefault(name, len(functions) + 1)
            fields += message(4, integer(1, function))
        out += message(4, fields)
    for name, index in functions.items():
        out += message(5, integer(1, index) + integer(2, string(name)))
    for value in strings:
        out += message(6, value.encode())
    return gzip.compress(out, mtime=0)


def convert_checkpoints(capture: Path, expected_binary_sha256: str) -> None:
    binary = capture / "profiled-binary"
    if hashlib.sha256(binary.read_bytes()).hexdigest() != expected_binary_sha256:
        raise ValueError("Offline heap binary identity mismatch")
    notes = subprocess.check_output(["readelf", "-n", str(binary)], text=True, timeout=10)
    match = re.search(r"Build ID: ([0-9a-f]+)", notes)
    if not match:
        raise ValueError("Offline heap binary lacks ELF build ID")
    sources = sorted((capture / "heap").glob("*.jeheap"))
    if not sources or len(sources) > 10:
        raise ValueError(
            "Raw jemalloc checkpoints missing or excessive; rebuild the profiling target"
        )
    for raw in sources:
        metadata = raw.with_suffix(".json")
        summary = json.loads(metadata.read_text())
        executable = summary["executable"]
        rate, samples, mappings = parse_dump(raw.read_text())
        if rate != 1 << summary["sample_rate_log2"]:
            raise ValueError("Raw jemalloc sampling interval differs from checkpoint metadata")
        addresses = sorted({address for stack, _ in samples for address in stack})
        names = resolve(binary, target_addresses(binary, mappings, executable, addresses))
        raw.with_suffix(".pb.gz").write_bytes(
            encode(samples, mappings, names, match[1], executable)
        )
        summary.update(
            {
                "measurement": "sampled_in_use_heap",
                "symbolization": "offline_addr2line",
                "raw_sha256": hashlib.sha256(raw.read_bytes()).hexdigest(),
                "binary_sha256": expected_binary_sha256,
                "binary_build_id": match[1],
                "stack_samples": len(samples),
                "estimated_in_use_bytes": sum(w for _, w in samples),
                "resolved_target_addresses": len(names),
                "sampling_interval_bytes": rate,
            }
        )
        metadata.write_text(json.dumps(summary, indent=2) + "\n")

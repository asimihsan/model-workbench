"""Resolve the captured executable in a Linux x86-64 gperftools CPU profile.

The legacy CPU profile stores native-endian call chains followed by process
maps. See https://gperftools.github.io/gperftools/cpuprofile-fileformat.html.
"""

from __future__ import annotations

import re
import struct
import subprocess
from collections import Counter
from pathlib import Path

CPU_PROFILE = "gperftools.prof"
CPU_PROFILE_FREQUENCY = 100


def check_elf(binary: Path) -> None:
    with binary.open("rb") as source:
        header = source.read(20)
    if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\x3e\x00":
        raise ValueError("gperftools capture requires a little-endian x86-64 ELF executable")


def capture_environment(environment: dict[str, str], library: Path, output: Path) -> dict[str, str]:
    if re.search(r"[:\s]", str(library)):
        raise ValueError("LD_PRELOAD paths cannot contain colons or whitespace")
    # gperftools GetUniquePathFromEnv adds rank or PID suffixes in HPC jobs.
    # This standalone capture owns one output path in its own directory.
    overrides = {
        "CPUPROFILESIGNAL",
        "CPUPROFILE_PER_THREAD_TIMERS",
        "CPUPROFILE_REALTIME",
        "CPUPROFILE_TIMER_SIGNAL",
        "CPUPROFILE_USE_PID",
        "OMPI_HOME",
        "PMIX_RANK",
        "PMI_RANK",
        "SLURM_JOB_ID",
    }
    env = {key: value for key, value in environment.items() if key not in overrides}
    env.update(
        LD_PRELOAD=str(library),
        CPUPROFILE=str(output / CPU_PROFILE),
        CPUPROFILE_FREQUENCY=str(CPU_PROFILE_FREQUENCY),
    )
    return env


def read_profile(raw: bytes) -> tuple[int, Counter[tuple[int, ...]], str]:
    if len(raw) < 40:
        raise ValueError("truncated gperftools header")
    header = struct.unpack_from("<5Q", raw)
    if header[:3] != (0, 3, 0) or header[3] == 0 or header[4] != 0:
        raise ValueError("unsupported gperftools header")
    cursor = 40
    stacks: Counter[tuple[int, ...]] = Counter()
    while len(raw) - cursor >= 24:
        count, depth = struct.unpack_from("<2Q", raw, cursor)
        cursor += 16
        if not 1 <= depth <= (len(raw) - cursor) // 8:
            raise ValueError("invalid gperftools call chain depth")
        chain = struct.unpack_from(f"<{depth}Q", raw, cursor)
        cursor += depth * 8
        if (count, chain) == (0, (0,)):
            if not stacks:
                raise ValueError("gperftools profile has no CPU samples")
            return header[3], stacks, raw[cursor:].decode("utf-8", errors="surrogateescape")
        if not count or not chain[0]:
            raise ValueError("invalid gperftools sample record")
        stacks[chain] += count
    raise ValueError("gperftools profile is missing its mapping trailer")


def executable_ranges(
    maps: str, mapped_binary: str, headers: str, page_size: int
) -> list[tuple[int, int, int]]:
    if page_size <= 0 or page_size & (page_size - 1):
        raise ValueError("invalid page size in gperftools capture")
    load_addresses: dict[int, int] = {}
    for line in headers.splitlines():
        fields = line.split()
        if len(fields) >= 8 and fields[0] == "LOAD" and "E" in fields[6:-1]:
            offset, vaddr = (int(value, 16) for value in fields[1:3])
            aligned_offset = offset // page_size * page_size
            aligned_address = vaddr // page_size * page_size
            if load_addresses.setdefault(aligned_offset, aligned_address) != aligned_address:
                raise ValueError("ambiguous executable ELF load segment")

    ranges = []
    for line in maps.splitlines():
        fields = line.split(maxsplit=5)
        if len(fields) != 6 or "x" not in fields[1] or fields[5] != mapped_binary:
            continue
        if re.fullmatch(r"[0-9a-fA-F]+-[0-9a-fA-F]+", fields[0]) is None:
            raise ValueError("malformed captured gperftools executable mapping")
        low, high = (int(value, 16) for value in fields[0].split("-"))
        mapped_offset = int(fields[2], 16)
        if low >= high or mapped_offset not in load_addresses:
            raise ValueError("gperftools executable mapping does not match its ELF load segment")
        ranges.append((low, high, load_addresses[mapped_offset]))
    if not ranges:
        raise ValueError("gperftools profile has no mapping for the captured executable")
    return ranges


def resolve(
    binary: Path, mapped_binary: str, page_size: int, profile: Path
) -> tuple[Counter[str], int]:
    check_elf(binary)
    period_us, chains, maps = read_profile(profile.read_bytes())
    headers = subprocess.check_output(["readelf", "-lW", str(binary)], text=True, timeout=30)
    ranges = executable_ranges(maps, mapped_binary, headers, page_size)

    def elf_address(pc: int) -> int | None:
        return next(
            (pc - start + address for start, end, address in ranges if start <= pc < end), None
        )

    # A non-leaf PC is a return address. Subtract one to keep it inside the caller.
    normalized = {
        chain: tuple(elf_address(pc - (index > 0)) for index, pc in enumerate(chain))
        for chain in chains
    }
    offsets = sorted(
        {offset for chain in normalized.values() for offset in chain if offset is not None}
    )
    if not offsets:
        raise ValueError("gperftools profile has no samples in the captured executable")
    lines = subprocess.check_output(
        ["addr2line", "-a", "-f", "-C", "-e", str(binary)],
        input="".join(f"{offset:#x}\n" for offset in offsets),
        text=True,
        timeout=180,
    ).splitlines()
    if len(lines) != 3 * len(offsets) or [int(line, 16) for line in lines[::3]] != offsets:
        raise ValueError("unexpected addr2line output for gperftools executable")
    symbols = {
        offset: name.replace(";", ":") if name != "??" else "[unknown executable frame]"
        for offset, name in zip(offsets, lines[1::3], strict=True)
    }
    result: Counter[str] = Counter()
    for chain, samples in chains.items():
        frames = [
            symbols[offset] if offset is not None else "[external]" for offset in normalized[chain]
        ]
        result[";".join(reversed(frames))] += samples
    return result, period_us

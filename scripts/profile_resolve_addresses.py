#!/usr/bin/env python3
# Copyright 2026 Asim Ihsan
#
# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# SPDX-License-Identifier: MPL-2.0

"""Resolve raw address frames left in inferno folded stacks.

`xctrace symbolicate` can leave an image's frames as bare addresses in the
time-profile export even when a matching dSYM exists. This tool rewrites those
frames by resolving each address with `atos` against the trace's **own record
of the process layout** — the `<binary>` elements the export carries, each
with a `path`, `load-addr`, `arch`, and `UUID` attribute. Three rules keep a
wrong resolution from masquerading as a right one:

1. **Load addresses come from the trace, never a guessed ASLR slide** — a
   slide guessed one page off still "resolves" every address, just into the
   wrong functions, producing a plausible and entirely false profile.
2. **Each address is offered only to the image whose recorded range owns
   it** (the nearest recorded load address at or below it) — `atos` happily
   maps any in-range offset, so an unbounded image could claim a neighbor's
   addresses with real-looking, wrong names.
3. **The on-disk file must carry the traced UUID** — a binary rebuilt after
   the capture symbolicates confidently and wrongly; on mismatch the image's
   addresses stay unresolved and the mismatch is reported.

Only frames that are exactly a hex address are rewritten; named frames pass
through untouched, and addresses `atos` cannot place (echoed back as hex,
possibly decorated with `(in image)`) are left as-is. Output is still mangled
where the image is Rust — run `rustfilt` downstream, exactly as the pipeline
already does. Called by `scripts/profile_analyze.py` between
collapsing stacks and demangling.

Usage: profile_resolve_addresses.py <table-xml> <folded-in> <folded-out>
"""

from __future__ import annotations

import bisect
import html
import re
import subprocess
import sys
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

BINARY_ELEMENT = re.compile(r"<binary\b[^>]*>")
ATTRIBUTE = re.compile(r'([\w-]+)="([^"]*)"')
HEX_FRAME = re.compile(r"^0x[0-9a-f]+$")


@dataclass(frozen=True)
class TraceImage:
    """One loaded image as the trace export recorded it."""

    path: str
    load_addr: int
    arch: str | None
    uuid: str | None


Resolver = Callable[[TraceImage, list[str]], list[str]]
UuidProber = Callable[[str], str | None]


def trace_images(table_xml: str) -> list[TraceImage]:
    """Every image the trace export recorded, sorted by load address.

    Duplicate records of one (path, load address) collapse; the same path at
    two load addresses stays as two images, because ownership is by address
    range, not by path.
    """
    seen: set[tuple[str, int]] = set()
    images: list[TraceImage] = []
    for element in BINARY_ELEMENT.findall(table_xml):
        attributes = {key: html.unescape(value) for key, value in ATTRIBUTE.findall(element)}
        path = attributes.get("path")
        load_addr = attributes.get("load-addr")
        if not path or not load_addr:
            continue
        key = (path, int(load_addr, 16))
        if key in seen:
            continue
        seen.add(key)
        images.append(
            TraceImage(
                path=path,
                load_addr=int(load_addr, 16),
                arch=attributes.get("arch"),
                uuid=(attributes.get("UUID") or "").lower() or None,
            )
        )
    images.sort(key=lambda image: image.load_addr)
    return images


def dwarfdump_uuid(image_path: str) -> str | None:
    """The on-disk image's (first-arch) UUID, or None when unreadable."""
    result = subprocess.run(
        ["xcrun", "dwarfdump", "--uuid", image_path],
        capture_output=True,
        check=False,
        encoding="utf-8",
    )
    for line in result.stdout.splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[0] == "UUID:":
            return parts[1].lower()
    return None


def atos_resolver(image: TraceImage, addresses: list[str]) -> list[str]:
    """Resolve addresses with atos against one traced image.

    The `-arch` is the trace's record for the image (system images are
    `arm64e` while workload binaries are `arm64`; the host's machine arch is
    the wrong answer for one of them). An atos failure for one image resolves
    nothing — echo the addresses back — rather than aborting the pipeline
    after a full capture.
    """
    arch_args = ["-arch", image.arch] if image.arch else []
    result = subprocess.run(
        ["xcrun", "atos", "-o", image.path, *arch_args, "-l", hex(image.load_addr), *addresses],
        capture_output=True,
        check=False,
        encoding="utf-8",
    )
    if result.returncode != 0:
        print(
            f"warning: atos failed for {image.path} (exit {result.returncode}); "
            "leaving its frames unresolved",
            file=sys.stderr,
        )
        return list(addresses)
    names = result.stdout.splitlines()
    if len(names) != len(addresses):
        raise ValueError(f"atos returned {len(names)} names for {len(addresses)} addresses")
    return names


def strip_atos_decoration(name: str) -> str:
    """Reduce an atos resolution to the bare symbol.

    atos renders `symbol (in image) + offset` or `symbol (in image)
    (file:line)`; everything from ` (in ` onward is decoration. Offsets are
    dropped deliberately so all samples inside one function collapse into one
    frame, matching how xctrace-symbolicated frames aggregate.
    """
    return name.split(" (in ")[0]


def owner_of(address: int, images: list[TraceImage]) -> TraceImage | None:
    """The image whose recorded range owns `address`: the nearest recorded
    load address at or below it. The trace records no sizes, so this is the
    tightest bound its own data supports; an address below every image is
    unowned."""
    position = bisect.bisect_right([image.load_addr for image in images], address)
    if position == 0:
        return None
    return images[position - 1]


def rewrite_folded(
    folded: str,
    images: list[TraceImage],
    resolve: Resolver = atos_resolver,
    probe_uuid: UuidProber = dwarfdump_uuid,
) -> tuple[str, int]:
    """Rewrite bare-address frames; returns (rewritten text, unresolved count).

    Each address goes only to its owning image (see [`owner_of`]), and only
    when the on-disk file still carries the traced UUID — a rebuilt binary
    would symbolicate confidently and wrongly, the exact failure this tool
    exists to prevent, so its addresses stay unresolved and the mismatch is
    reported instead.
    """
    addresses = {
        frame
        for line in folded.splitlines()
        for frame in line.rpartition(" ")[0].split(";")
        if HEX_FRAME.match(frame)
    }
    if not addresses:
        return folded, 0

    by_owner: dict[TraceImage, list[str]] = {}
    unresolved = 0
    for address in sorted(addresses):
        owner = owner_of(int(address, 16), images)
        if owner is None:
            unresolved += 1
        else:
            by_owner.setdefault(owner, []).append(address)

    resolved: dict[str, str] = {}
    for image, owned in by_owner.items():
        if not Path(image.path).exists():
            unresolved += len(owned)
            continue
        disk_uuid = probe_uuid(image.path)
        if image.uuid and disk_uuid != image.uuid:
            print(
                f"warning: {image.path} on disk (UUID {disk_uuid}) is not the "
                f"traced image (UUID {image.uuid}); rebuilt since the capture? "
                "Leaving its frames unresolved.",
                file=sys.stderr,
            )
            unresolved += len(owned)
            continue
        names = resolve(image, owned)
        for address, name in zip(owned, names, strict=True):
            bare = strip_atos_decoration(name.strip())
            if HEX_FRAME.match(bare):
                unresolved += 1
            else:
                resolved[address] = bare

    if resolved:
        folded = "\n".join(_rewrite_line(line, resolved) for line in folded.split("\n"))
    return folded, unresolved


def _rewrite_line(line: str, resolved: dict[str, str]) -> str:
    """Replace whole frames only — an address embedded in a larger frame
    stays untouched, so the rewrite cannot corrupt already-named frames."""
    stack, separator, count = line.rpartition(" ")
    if not separator:
        return line
    frames = (resolved.get(frame, frame) for frame in stack.split(";"))
    return ";".join(frames) + separator + count


def main() -> int:
    if len(sys.argv) != 4:
        print(
            "usage: profile_resolve_addresses.py <table-xml> <folded-in> <folded-out>",
            file=sys.stderr,
        )
        return 2
    table_xml, folded_in, folded_out = sys.argv[1:4]
    images = trace_images(Path(table_xml).read_text(encoding="utf-8"))
    folded = Path(folded_in).read_text(encoding="utf-8")
    rewritten, unresolved = rewrite_folded(folded, images)
    Path(folded_out).write_text(rewritten, encoding="utf-8")
    if unresolved:
        print(
            f"warning: {unresolved} address frame(s) remain unresolved "
            "(dead code, stubs, images without symbols, or UUID mismatches)",
            file=sys.stderr,
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

# Reused unchanged from constraint-solver for Model Workbench.

"""Read the exact private pilot Callgrind format, never export raw labels."""

import re
from collections import Counter
from collections.abc import Sequence
from pathlib import Path

NAME_LIMIT = 10000


class Rejected(Exception):
    """Stable reason for rejecting profiling evidence."""


def check(condition: object, code: str) -> None:
    if not condition:
        raise Rejected(code)


def positive_number(value: str) -> int:
    check(re.fullmatch("[1-9][0-9]{0,19}", value) is not None, "callgrind-number")
    number = int(value)
    check(number <= (1 << 64) - 1, "callgrind-number")
    return number


def profile_counts(
    data: bytes, binary: Path, arguments: Sequence[str], expected_pid: int
) -> tuple[int, Counter[str]]:
    """Read one uncompressed Callgrind event and exclude inclusive edge lines."""
    lines = data.decode("utf-8").splitlines()
    check(lines and lines[0] == "# callgrind format", "callgrind-format")
    headers = {}
    obj = function = None
    total = 0
    calls = False
    counts: Counter[str] = Counter()
    for raw in lines[1:]:
        line = raw.strip()
        if not line:
            continue
        check("totals" not in headers, "callgrind-final-totals")
        if line.startswith("#"):
            check(line != "# callgrind format" and not calls, "callgrind-format")
            continue
        cost = re.fullmatch(r"([0-9]+)(?:[ \t]+([0-9]{1,20}))?", line)
        if cost:
            if headers.get("events") != "Ir" or function is None:
                raise Rejected("callgrind-cost-context")
            value = int(cost[2] or "0")
            check(value <= (1 << 64) - 1, "callgrind-number")
            if calls:
                calls = False
                continue
            total += value
            if obj == str(binary) and value > 0:
                counts[function] += value
            continue
        check(not calls, "callgrind-call-cost")
        if line.startswith("calls="):
            check(
                function is not None
                and re.fullmatch(r"calls=[0-9]+[ \t]+[0-9]+", line) is not None,
                "callgrind-call-cost",
            )
            calls = True
        elif field := re.fullmatch(r"(ob|fn|fl|fi|fe|cob|cfn|cfi|cfl)=(.*)", line):
            kind, value = field.groups()
            check(
                value and not re.match(r"\([0-9]+\)", value),
                "callgrind-compressed-name",
            )
            if kind == "ob":
                obj, function = value, None
            elif kind == "fn":
                function = value
        elif header := re.fullmatch(r"([a-z]+):[ \t]*(.*)", line):
            kind, value = header.groups()
            if kind == "desc":
                continue
            check(
                kind
                in {
                    "version",
                    "creator",
                    "pid",
                    "cmd",
                    "part",
                    "positions",
                    "events",
                    "summary",
                    "totals",
                }
                and kind not in headers,
                "callgrind-header",
            )
            headers[kind] = value
        else:
            raise Rejected("callgrind-format")
    check(
        not calls
        and headers.get("version") == "1"
        and headers.get("part") == "1"
        and headers.get("positions", "line") == "line"
        and headers.get("events") == "Ir"
        and headers.get("pid") == str(expected_pid)
        and headers.get("cmd") == " ".join((str(binary), *arguments)),
        "callgrind-identity",
    )
    check(
        positive_number(headers.get("totals", "")) == total
        and positive_number(headers.get("summary", "")) >= total,
        "callgrind-final-totals",
    )
    check(
        0 < len(counts) <= NAME_LIMIT and sum(counts.values()) <= total,
        "callgrind-own-binary",
    )
    return total, counts

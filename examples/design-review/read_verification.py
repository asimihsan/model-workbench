"""Check which source, inventory and Markdown a trusted review receipt covers."""

import argparse
import hashlib
import json
import sys
from pathlib import Path
from typing import Never, cast

INVENTORY_PREFIX = "model-workbench/review-inventory/"
RECEIPT_SCHEMA = "model-workbench/review-verification/v1"
ARTIFACT_LIMIT = 16 * 1024 * 1024
RECEIPT_LIMIT = 32 * 1024
FIELDS = (
    ("entries", "check", 256),
    ("recordings", "recording", 8),
    ("temporal_comparisons", "temporal_comparison", 8),
)


def read_bounded(path: Path, limit: int) -> bytes:
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"{path.name} exceeds {limit} bytes")
    return data


def unique_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON field {key!r}")
        result[key] = value
    return result


def reject_constant(value: str) -> Never:
    raise ValueError(f"invalid JSON constant {value}")


def object_field(value: object, label: str) -> dict[str, object]:
    if not isinstance(value, dict):
        raise TypeError(f"expected {label} to be an object")
    return cast("dict[str, object]", value)


def inventory_items(inventory: dict[str, object], version: str) -> list[str]:
    field_count = {"v1": 1, "v2": 2, "v3": 3, "v4": 3}[version]
    fields = FIELDS[:field_count]
    expected = {"header", *(field for field, _, _ in fields)}
    if version == "v4":
        expected.add("selection")
    if inventory.keys() != expected:
        raise ValueError("inventory fields do not match the declared version")
    kinds: list[str] = []
    for field, kind, maximum in fields:
        rows = inventory.get(field)
        if not isinstance(rows, list) or len(rows) > maximum:
            raise ValueError(f"invalid inventory {field}")
        if (version, field) in (("v2", "recordings"), ("v3", "temporal_comparisons")) and not rows:
            raise ValueError(f"inventory {version} requires {field}")
        for row in rows:
            item_id = object_field(row, field).get("id")
            if type(item_id) is not int or item_id != len(kinds) + 1:
                raise ValueError("inventory IDs must follow the declared order")
            kinds.append(kind)
    if not kinds or kinds[0] != "check":
        raise ValueError("the inventory must include at least one check")
    return kinds


def read_json(data: bytes, label: str) -> dict[str, object]:
    return object_field(
        json.loads(
            data.decode("utf-8"),
            object_pairs_hook=unique_object,
            parse_constant=reject_constant,
        ),
        label,
    )


def read_receipt(source: bytes, inventory_bytes: bytes, review: bytes, receipt: bytes) -> int:
    inventory = read_json(inventory_bytes, "inventory")
    report = read_json(receipt, "verification")
    header = object_field(inventory.get("header"), "inventory header")
    status = report.get("status")
    if report.get("schema") != RECEIPT_SCHEMA or status not in ("complete", "unresolved"):
        raise ValueError("unsupported review verification schema or status")
    if report.keys() != {
        "schema",
        "status",
        "source_sha256",
        "inventory_sha256",
        "review_sha256",
        "items",
    }:
        raise ValueError("unexpected review verification fields")
    schema = header.get("schema")
    if not isinstance(schema, str) or not schema.startswith(INVENTORY_PREFIX):
        raise ValueError("unsupported review inventory schema")
    version = schema.removeprefix(INVENTORY_PREFIX)
    if version not in ("v1", "v2", "v3", "v4"):
        raise ValueError("unsupported review inventory schema")
    for label, data in (("source", source), ("inventory", inventory_bytes), ("review", review)):
        if report.get(f"{label}_sha256") != hashlib.sha256(data).hexdigest():
            raise ValueError(f"receipt identifies different {label} bytes")
    if report["source_sha256"] != header.get("source_sha256"):
        raise ValueError("inventory identifies a different source")

    expected_kinds = inventory_items(inventory, version)
    items = report.get("items")
    if not isinstance(items, list) or len(items) != len(expected_kinds):
        raise ValueError("receipt does not account for the entire inventory")
    cited = 0
    for index, (row, expected_kind) in enumerate(zip(items, expected_kinds, strict=True), 1):
        item = object_field(row, "receipt item")
        item_id = item.get("id")
        disposition = item.get("disposition")
        if (
            item.keys() != {"id", "kind", "disposition"}
            or type(item_id) is not int
            or item_id != index
            or item.get("kind") != expected_kind
            or disposition not in ("cited", "omitted")
        ):
            raise ValueError(f"invalid receipt item {index}")
        cited += disposition == "cited"

    missing = "0"
    if version == "v4":
        missing = object_field(inventory.get("selection"), "inventory selection").get(
            "missing_combinations"
        )
        if (
            not isinstance(missing, str)
            or not missing.isascii()
            or not missing.isdecimal()
            or len(missing) > 20
            or str(int(missing)) != missing
            or int(missing) >= 2**64
        ):
            raise ValueError("invalid missing combination count")
    print(f"{status}: {cited} cited, {len(items) - cited} omitted, {missing} missing combinations")
    return 3 if status == "unresolved" else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("inventory", type=Path)
    parser.add_argument("review", type=Path)
    parser.add_argument("receipt", type=Path)
    args = parser.parse_args()
    try:
        return read_receipt(
            read_bounded(args.source, ARTIFACT_LIMIT),
            read_bounded(args.inventory, ARTIFACT_LIMIT),
            read_bounded(args.review, ARTIFACT_LIMIT),
            read_bounded(args.receipt, RECEIPT_LIMIT),
        )
    except (OSError, ValueError, TypeError, RecursionError) as error:
        print(f"review verification: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())

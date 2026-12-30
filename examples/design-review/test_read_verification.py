"""Exercise the automation example against independent public fixtures."""

import contextlib
import hashlib
import io
import json
import unittest
from typing import Any

from read_verification import read_receipt

SOURCE = b"model Review {}\n"
REVIEW = b"An explanation with an intentional omission.\n"


def encode(value: dict[str, Any]) -> bytes:
    return json.dumps(value).encode()


def fixture(version: int) -> tuple[bytes, dict[str, Any]]:
    source_sha256 = hashlib.sha256(SOURCE).hexdigest()
    inventory: dict[str, Any] = {
        "header": {
            "schema": f"model-workbench/review-inventory/v{version}",
            "source_sha256": source_sha256,
        },
        "entries": [{"id": 1}],
    }
    kinds = ["check"]
    if version >= 2:
        inventory["recordings"] = [{"id": 2}]
        kinds.append("recording")
    if version >= 3:
        inventory["temporal_comparisons"] = [{"id": 3}]
        kinds.append("temporal_comparison")
    if version == 4:
        inventory["selection"] = {"missing_combinations": "1"}
    raw = encode(inventory)
    return raw, {
        "schema": "model-workbench/review-verification/v1",
        "status": "complete",
        "source_sha256": source_sha256,
        "inventory_sha256": hashlib.sha256(raw).hexdigest(),
        "review_sha256": hashlib.sha256(REVIEW).hexdigest(),
        "items": [
            {"id": index, "kind": kind, "disposition": "cited" if index == 1 else "omitted"}
            for index, kind in enumerate(kinds, 1)
        ],
    }


class ReviewReceiptTests(unittest.TestCase):
    def test_consume_each_inventory_version(self) -> None:
        for version, kinds, missing in [(1, 1, 0), (2, 2, 0), (3, 3, 0), (4, 3, 1)]:
            with self.subTest(version=version), contextlib.redirect_stdout(io.StringIO()) as out:
                inventory, receipt = fixture(version)
                self.assertEqual(read_receipt(SOURCE, inventory, REVIEW, encode(receipt)), 0)
                self.assertEqual(
                    out.getvalue(),
                    f"complete: 1 cited, {kinds - 1} omitted, {missing} missing combinations\n",
                )

    def test_unresolved_status_survives_explicit_omissions(self) -> None:
        inventory, receipt = fixture(4)
        receipt["status"] = "unresolved"
        with contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(read_receipt(SOURCE, inventory, REVIEW, encode(receipt)), 3)
            self.assertTrue(out.getvalue().startswith("unresolved: "))

    def test_whitespace_changes_are_visible_in_each_bound_input(self) -> None:
        inventory, receipt = fixture(4)
        for index, label in enumerate(("source", "inventory", "review")):
            with (
                self.subTest(input=label),
                self.assertRaisesRegex(ValueError, f"different {label}"),
            ):
                inputs = [SOURCE, inventory, REVIEW]
                inputs[index] += b"\n"
                read_receipt(*inputs, encode(receipt))

    def test_reject_malformed_coverage_even_with_matching_digests(self) -> None:
        for field, value in [
            ("id", True),
            ("id", 2),
            ("kind", "recording"),
            ("disposition", "pending"),
        ]:
            with (
                self.subTest(field=field, value=value),
                self.assertRaisesRegex(ValueError, "invalid receipt item 1"),
            ):
                inventory, receipt = fixture(4)
                receipt["items"][0][field] = value
                read_receipt(SOURCE, inventory, REVIEW, encode(receipt))
        inventory, receipt = fixture(4)
        receipt["items"].pop()
        with self.assertRaisesRegex(ValueError, "entire inventory"):
            read_receipt(SOURCE, inventory, REVIEW, encode(receipt))

    def test_reject_duplicate_fields_and_non_finite_json(self) -> None:
        inventory, receipt = fixture(4)
        raw = encode(receipt)
        for malformed, label in [
            (
                raw.replace(b'"status":', b'"status":"complete","status":', 1),
                "duplicate JSON field",
            ),
            (raw.replace(b'"id": 1', b'"id": NaN', 1), "invalid JSON constant"),
        ]:
            with self.subTest(error=label), self.assertRaisesRegex(ValueError, label):
                read_receipt(SOURCE, inventory, REVIEW, malformed)

    def test_inventory_version_cannot_hide_additional_evidence(self) -> None:
        for version, field, value in [
            (1, "recordings", [{"id": 2}]),
            (2, "temporal_comparisons", [{"id": 3}]),
            (3, "selection", {"missing_combinations": "1"}),
        ]:
            with self.subTest(version=version):
                original, receipt = fixture(version)
                inventory = json.loads(original)
                inventory[field] = value
                raw = encode(inventory)
                receipt["inventory_sha256"] = hashlib.sha256(raw).hexdigest()
                with self.assertRaisesRegex(ValueError, "fields do not match"):
                    read_receipt(SOURCE, raw, REVIEW, encode(receipt))

    def test_requires_utf8_report_bytes(self) -> None:
        inventory, receipt = fixture(4)
        with self.assertRaises(UnicodeDecodeError):
            read_receipt(SOURCE, inventory, REVIEW, json.dumps(receipt).encode("utf-16"))

"""Check field reference generation with versioned report schema shapes."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from render_report_schema import DRAFT, fields, render


class SchemaReferenceTests(TestCase):
    def test_requiredness_is_local_to_each_alternative(self) -> None:
        schema = {
            "oneOf": [
                {
                    "properties": {"status": {"const": "checked"}, "result": {"type": "object"}},
                    "required": ["status", "result"],
                },
                {
                    "properties": {"status": {"const": "error"}, "diagnostic": {"type": "object"}},
                    "required": ["status"],
                },
            ],
        }
        self.assertEqual(
            list(fields(schema)),
            [
                ("#/oneOf/0/properties/result", "Required here", 'type "object"'),
                ("#/oneOf/0/properties/status", "Required here", 'const "checked"'),
                ("#/oneOf/1/properties/diagnostic", "See schema", 'type "object"'),
                ("#/oneOf/1/properties/status", "Required here", 'const "error"'),
            ],
        )

    def test_reference_points_to_definitions_and_nested_array_fields(self) -> None:
        schema = {
            "$schema": DRAFT,
            "properties": {"rows": {"items": {"$ref": "#/$defs/Row"}}},
            "$defs": {"Row": {"properties": {"source/~id": {"type": "string"}}}},
        }
        with TemporaryDirectory() as directory:
            path = Path(directory) / "check-all-v2.json"
            path.write_text(json.dumps(schema), encoding="utf-8")
            reference = render(path)
        self.assertIn("[JSON Schema](check-all-v2.json)", reference)
        self.assertIn("#/$defs/Row/properties/source~1~0id", reference)
        self.assertIn('#/properties/rows/items` | Array item | `$ref "#/$defs/Row"', reference)

    def test_predicates_do_not_declare_required_fields(self) -> None:
        schema = {
            "properties": {"proof": {"type": "object"}, "diagnostic": {"type": "object"}},
            "if": {
                "required": ["proof", "diagnostic"],
                "properties": {"proof": {"required": ["status"], "properties": {"status": {}}}},
            },
            "then": {"properties": {"result": {"type": "object"}}, "required": ["result"]},
        }
        self.assertEqual(
            list(fields(schema)),
            [
                ("#/properties/diagnostic", "See schema", 'type "object"'),
                ("#/properties/proof", "See schema", 'type "object"'),
                ("#/then/properties/result", "Required here", 'type "object"'),
            ],
        )

    def test_boolean_field_and_item_schemas(self) -> None:
        self.assertEqual(
            list(fields({"properties": {"excluded": False, "rows": {"items": True}}})),
            [
                ("#/properties/excluded", "See schema", "No values allowed"),
                ("#/properties/rows", "See schema", "See the schema for constraints"),
                ("#/properties/rows/items", "Array item", "Any value"),
            ],
        )

    def test_rejects_the_wrong_draft_or_an_empty_reference(self) -> None:
        with TemporaryDirectory() as directory:
            path = Path(directory) / "check-v2.json"
            for schema in ({}, {"$schema": DRAFT}):
                with self.subTest(schema=schema):
                    path.write_text(json.dumps(schema), encoding="utf-8")
                    with self.assertRaises(ValueError):
                        render(path)

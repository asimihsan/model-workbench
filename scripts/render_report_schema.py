"""Render the field declarations in a generated Workbench JSON Schema."""

import argparse
import json
from collections.abc import Iterator, Mapping
from pathlib import Path
from typing import cast

type Schema = Mapping[str, object] | bool
DRAFT = "https://json-schema.org/draft/2020-12/schema"


def schema_map(value: object) -> dict[str, Schema]:
    if not isinstance(value, dict) or any(
        not isinstance(item, (dict, bool)) for item in value.values()
    ):
        raise ValueError("expected named schemas")
    return cast("dict[str, Schema]", value)


def pointer_token(value: str) -> str:
    return value.replace("~", "~0").replace("/", "~1")


def describe(schema: Schema) -> str:
    if isinstance(schema, bool):
        return "Any value" if schema else "No values allowed"
    parts = []
    for key in ("$ref", "type", "const", "enum"):
        if key in schema:
            parts.append(f"{key} {json.dumps(schema[key], ensure_ascii=False)}")
    return ", ".join(parts) or "See the schema for constraints"


def fields(schema: Schema, pointer: str = "#") -> Iterator[tuple[str, str, str]]:
    if isinstance(schema, bool):
        return
    required = schema.get("required", [])
    if not isinstance(required, list) or any(not isinstance(field, str) for field in required):
        raise ValueError("expected required field names")
    for name, member in sorted(schema_map(schema.get("properties", {})).items()):
        child = f"{pointer}/properties/{pointer_token(name)}"
        yield child, "Required here" if name in required else "See schema", describe(member)
        yield from fields(member, child)

    for key in ("allOf", "anyOf", "oneOf", "prefixItems"):
        if key in schema:
            alternatives = schema[key]
            if not isinstance(alternatives, list):
                raise ValueError(f"expected a list for {key}")
            for index, member in enumerate(alternatives):
                if isinstance(member, dict):
                    yield from fields(cast("Schema", member), f"{pointer}/{key}/{index}")

    for key in ("items", "then", "else", "additionalProperties"):
        member = schema.get(key)
        if isinstance(member, (dict, bool)):
            child = f"{pointer}/{key}"
            if key == "items":
                yield child, "Array item", describe(cast("Schema", member))
            yield from fields(cast("Schema", member), child)

    for name, member in sorted(schema_map(schema.get("$defs", {})).items()):
        child = f"{pointer}/$defs/{pointer_token(name)}"
        yield child, "Definition", describe(member)
        yield from fields(member, child)


def render(schema_path: Path) -> str:
    raw: object = json.loads(schema_path.read_text(encoding="utf-8"))
    if not isinstance(raw, dict) or raw.get("$schema") != DRAFT:
        raise ValueError("expected a Draft 2020-12 object schema")
    declarations = list(fields(cast("Schema", raw)))
    if not declarations:
        raise ValueError("schema has no field declarations")
    rows = [
        f"# {schema_path.stem} field reference",
        "",
        "Paths locate declarations in the JSON Schema. Requiredness applies",
        "within the declaration's object or branch. Use the JSON Schema",
        "for complete validation, including conditional constraints.",
        "",
        f"[JSON Schema]({schema_path.name})",
        "",
        "| Schema path | Requiredness | Shape |",
        "| --- | --- | --- |",
    ]
    for path, required, shape in declarations:
        path = path.replace("|", "&#124;")
        shape = shape.replace("|", "&#124;")
        rows.append(f"| `{path}` | {required} | `{shape}` |")
    return "\n".join(rows) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("schema", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    reference = render(args.schema)
    with args.output.open("x", encoding="utf-8") as output:
        output.write(reference)


if __name__ == "__main__":
    main()

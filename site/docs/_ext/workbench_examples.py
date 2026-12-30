"""Render checked catalog sources and shared executable tutorial commands."""

import hashlib
import json
from dataclasses import asdict
from html import escape
from pathlib import Path, PurePosixPath

from catalog_schema import Catalog, Guide
from docutils import nodes
from docutils.parsers.rst.states import Inliner
from sphinx.application import Sphinx
from sphinx.environment import BuildEnvironment
from sphinx.util.docutils import SphinxDirective
from teaching import NOTES, annotated_source
from tutorial_cases import ROLLBACK, render

ROOT = Path(__file__).resolve().parents[3]


def root_url(env: BuildEnvironment, target: str) -> str:
    uri = env.app.builder.get_target_uri(env.docname)
    depth = (
        len(PurePosixPath(uri).parts)
        if uri.endswith("/")
        else max(0, len(PurePosixPath(uri).parts) - 1)
    )
    return "../" * (depth + 1) + target


def load_catalog(directive: SphinxDirective) -> Catalog:
    catalog = ROOT / "examples/catalog.json"
    directive.env.note_dependency(str(catalog))
    result: Catalog = json.loads(catalog.read_text())
    return result


class Tutorial(SphinxDirective):
    required_arguments = 1

    def run(self) -> list[nodes.Node]:
        self.env.note_dependency(str(ROOT / "scripts/tutorial_cases.py"))
        name = self.arguments[0]
        commands = nodes.literal_block(text=render(name), language="fish")
        if name != "rollback":
            return [commands]
        [example] = [item for item in load_catalog(self)["examples"] if item["id"] == name]
        if (example["source"], example["scenario"], example["property"]) != (
            ROLLBACK.model,
            ROLLBACK.baseline,
            ROLLBACK.invariant,
        ):
            raise self.error("The Rollback exercise differs from the catalog selection")
        source = ROOT / ROLLBACK.model
        self.env.note_dependency(str(source))
        content = source.read_bytes()
        payload = {
            **asdict(ROLLBACK),
            "source": content.decode("utf-8"),
            "source_sha256": hashlib.sha256(content).hexdigest(),
        }
        data = escape(json.dumps(payload, sort_keys=True))
        manifest = nodes.raw("", f'<div hidden id="rollback-exercise">{data}</div>', format="html")
        return [commands, manifest]


class CatalogIndex(SphinxDirective):
    def run(self) -> list[nodes.Node]:
        listing = nodes.bullet_list()
        for example in load_catalog(self)["examples"]:
            paragraph = nodes.paragraph()
            paragraph += nodes.reference(
                text=example["title"],
                refuri=root_url(self.env, f"docs/models/{example['id']}/"),
            )
            paragraph += nodes.Text(" — " + example["description"])
            listing += nodes.list_item("", paragraph)
        return [listing]


class Examples(SphinxDirective):
    optional_arguments = 1

    def run(self) -> list[nodes.Node]:
        examples = load_catalog(self)["examples"]
        if self.arguments:
            examples = [example for example in examples if example["id"] == self.arguments[0]]
            if not examples:
                raise self.error(f"Unknown catalog example: {self.arguments[0]}")
        result: list[nodes.Node] = []
        for example in examples:
            source = ROOT / example["source"]
            self.env.note_dependency(str(source))
            section = (
                nodes.container(ids=[example["id"]])
                if self.arguments
                else nodes.section(ids=[example["id"]])
            )
            if not self.arguments:
                section += nodes.title(text=example["title"])
            section += nodes.paragraph(text=example["description"])
            section.extend(guide_nodes(example["guide"]))
            paragraph = nodes.paragraph()
            paragraph += nodes.reference(
                text="Open in the workbench",
                refuri=root_url(self.env, "workbench/?example=" + example["id"]),
            )
            paragraph += nodes.Text(" · ")
            paragraph += nodes.reference(
                text="Download source", refuri=root_url(self.env, example["source"])
            )
            section += paragraph
            if example["id"] in NOTES:
                self.env.note_dependency(str(ROOT / "scripts/teaching.py"))
                section += nodes.paragraph(
                    text=(
                        "Teaching comments below explain the example. "
                        "Download the canonical source to run it."
                    )
                )
                text = annotated_source(ROOT, example["id"])
            else:
                text = source.read_text()
            section += nodes.literal_block(text=text, language="text")
            result.append(section)
        return result


def guide_nodes(guide: Guide) -> list[nodes.Node]:
    """The same model explanations are rendered by docs and Leptos."""
    result: list[nodes.Node] = [nodes.paragraph(text=guide["purpose"])]
    for title, values in [
        ("What the state represents", guide["state"]),
        ("What can happen", guide["actions"]),
        ("Assumptions and bounds", guide["assumptions"]),
        ("What this does not establish", guide["nonclaims"]),
    ]:
        result.append(nodes.rubric(text=title))
        listing = nodes.bullet_list()
        for value in values:
            listing += nodes.list_item("", nodes.paragraph(text=value))
        result.append(listing)
    for title, values in [
        ("Scenarios", guide["scenarios"]),
        ("Questions you can ask", guide["properties"]),
    ]:
        result.append(nodes.rubric(text=title))
        definitions = nodes.definition_list()
        for value in values:
            definitions += nodes.definition_list_item(
                "",
                nodes.term(text=value["name"]),
                nodes.definition("", nodes.paragraph(text=value["explanation"])),
            )
        result.append(definitions)
    result.append(nodes.rubric(text="Reading the evidence"))
    for key, value in guide["outcomes"].items():
        result.append(nodes.paragraph(text=f"{key.capitalize()}: {value}"))
    result.append(nodes.rubric(text="Further reading"))
    for reference in guide["references"]:
        paragraph = nodes.paragraph()
        paragraph += nodes.reference(text=reference["title"], refuri=reference["url"])
        paragraph += nodes.Text(" — " + reference["context"])
        result.append(paragraph)
    return result


class Annotated(SphinxDirective):
    required_arguments = 1

    def run(self) -> list[nodes.Node]:
        identifier = self.arguments[0]
        example = next(item for item in load_catalog(self)["examples"] if item["id"] == identifier)
        self.env.note_dependency(str(ROOT / example["source"]))
        self.env.note_dependency(str(ROOT / "scripts/teaching.py"))
        return [nodes.literal_block(text=annotated_source(ROOT, identifier), language="text")]


def workbench_role(
    name: str,
    rawtext: str,
    text: str,
    lineno: int,
    inliner: Inliner,
    options: dict[str, object] | None = None,
    content: list[str] | None = None,
) -> tuple[list[nodes.Node], list[nodes.system_message]]:
    env: BuildEnvironment = inliner.document.settings.env
    target = "workbench/"
    if text.endswith(">") and " <" in text:
        text, identifier = text[:-1].rsplit(" <", 1)
        catalog = ROOT / "examples/catalog.json"
        env.note_dependency(str(catalog))
        models: Catalog = json.loads(catalog.read_text())
        if identifier not in {model["id"] for model in models["examples"]}:
            raise ValueError(f"Unknown Workbench example {identifier!r} in {env.docname}")
        target += "?example=" + identifier
    return [nodes.reference(rawtext, text, refuri=root_url(env, target), **(options or {}))], []


def setup(app: Sphinx) -> dict[str, str | bool]:
    app.add_directive("workbench-catalog", CatalogIndex)
    app.add_directive("workbench-examples", Examples)
    app.add_directive("workbench-tutorial", Tutorial)
    app.add_directive("workbench-annotated", Annotated)
    app.add_role("workbench", workbench_role)
    return {"version": "1", "parallel_read_safe": True, "parallel_write_safe": True}

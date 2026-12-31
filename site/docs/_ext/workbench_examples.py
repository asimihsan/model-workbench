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
from tutorial_cases import CASES, FENCING, ROLLBACK, render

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
        if name == "fencing":
            source = ROOT / FENCING
            self.env.note_dependency(str(source))
            content = source.read_bytes()
            questions = []
            for step in CASES[name]:
                if step.args[0] == "check":
                    _, model, scenario_flag, scenario, prop_flag, prop, *_ = step.args
                    if (model, scenario_flag, prop_flag) != (FENCING, "--scenario", "--property"):
                        raise self.error("Fencing exercise differs from the checked command")
                    questions.append([scenario, prop, step.verdict])
            data = escape(
                json.dumps(
                    {
                        "source": content.decode("utf-8"),
                        "digest": hashlib.sha256(content).hexdigest(),
                        "questions": questions,
                    }
                )
            )
            return [
                commands,
                nodes.raw("", f'<div hidden id="fence-data">{data}</div>', format="html"),
            ]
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
                nodes.container(
                    ids=[] if example["id"] in self.state.document.ids else [example["id"]]
                )
                if self.arguments
                else nodes.section(ids=[example["id"]])
            )
            if not self.arguments:
                section += nodes.title(text=example["title"])
            section += nodes.paragraph(text=example["description"])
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
            lesson = {
                "fencing": ("Investigate a delayed write", "fencing"),
                "workshop-claims": ("Test cleanup under different schedules", "workshop-claims"),
                "durable-inbox": ("Investigate a duplicate effect", "recording-tutorial"),
                "startup": ("Write a dependency rule", "tutorial"),
                "two-phase-commit": ("Test a broken timeout", "two-phase-commit"),
                "order-delivery": ("Compare the repairs", "order-delivery-review"),
                "session-reads": ("Compare read policies after failover", "session-reads"),
                "ben-or": ("Explore randomized agreement", "ben-or-tutorial"),
            }.get(example["id"])
            if lesson and self.env.docname.startswith("models/"):
                label, page = lesson
                paragraph += nodes.Text(" · ")
                paragraph += nodes.reference(text=label, refuri=root_url(self.env, f"docs/{page}/"))
            section.extend(guide_nodes(example["guide"], example["id"]))
            code = guide_section(example["id"], "Model source")
            section += code
            if example["id"] in NOTES:
                self.env.note_dependency(str(ROOT / "scripts/teaching.py"))
                code += nodes.paragraph(
                    text=(
                        "Teaching comments below explain the example. "
                        "Download the canonical source to run it."
                    )
                )
                text = annotated_source(ROOT, example["id"])
            else:
                text = source.read_text()
            code += nodes.literal_block(text=text, language="text")
            code += nodes.paragraph(
                "",
                "",
                nodes.reference(
                    text="Choose another example", refuri=root_url(self.env, "docs/examples/")
                ),
            )
            result.append(section)
        return result


def guide_section(identifier: str, title: str) -> nodes.section:
    section = nodes.section(ids=[f"{identifier}-{nodes.make_id(title)}"])
    section += nodes.title(text=title)
    return section


def guide_nodes(guide: Guide, identifier: str) -> list[nodes.Node]:
    """The same model explanations are rendered by docs and Leptos."""
    result: list[nodes.Node] = [nodes.paragraph(text=guide["purpose"])]
    for title, values in [
        ("What the state represents", guide["state"]),
        ("What can happen", guide["actions"]),
        ("Assumptions and bounds", guide["assumptions"]),
        ("What this does not establish", guide["nonclaims"]),
    ]:
        section = guide_section(identifier, title)
        result.append(section)
        listing = nodes.bullet_list()
        for value in values:
            listing += nodes.list_item("", nodes.paragraph(text=value))
        section += listing
    for title, values in [
        ("Scenarios", guide["scenarios"]),
        ("Questions you can ask", guide["properties"]),
    ]:
        section = guide_section(identifier, title)
        result.append(section)
        definitions = nodes.definition_list()
        for value in values:
            definitions += nodes.definition_list_item(
                "",
                nodes.term(text=value["name"]),
                nodes.definition("", nodes.paragraph(text=value["explanation"])),
            )
        section += definitions
    section = guide_section(identifier, "Reading the evidence")
    result.append(section)
    for key, value in guide["outcomes"].items():
        section += nodes.paragraph(text=f"{key.capitalize()}: {value}")
    section = guide_section(identifier, "Further reading")
    result.append(section)
    for reference in guide["references"]:
        paragraph = nodes.paragraph()
        paragraph += nodes.reference(text=reference["title"], refuri=reference["url"])
        paragraph += nodes.Text(" — " + reference["context"])
        section += paragraph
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
        known = {model["id"] for model in models["examples"]}
        fragment = ""
        if identifier in {
            "fencing#handoff-guide",
            "print-shop#relaxation-heading",
            "durable-inbox#recording-heading",
        }:
            identifier, fragment = identifier.split("#")
            fragment = "#" + fragment
        if identifier not in known | {
            "worker-a",
            "worker-b",
            "backup-upload",
            "backup-reconnect",
            "invitation-reissue",
            "startup-pair",
            "delivery-policy",
        }:
            raise ValueError(f"Unknown Workbench example {identifier!r} in {env.docname}")
        target += "?example=" + identifier + fragment
    return [nodes.reference(rawtext, text, refuri=root_url(env, target), **(options or {}))], []


def setup(app: Sphinx) -> dict[str, str | bool]:
    app.add_directive("workbench-catalog", CatalogIndex)
    app.add_directive("workbench-examples", Examples)
    app.add_directive("workbench-tutorial", Tutorial)
    app.add_directive("workbench-annotated", Annotated)
    app.add_role("workbench", workbench_role)
    return {"version": "1", "parallel_read_safe": True, "parallel_write_safe": True}

"""Assemble one static introduction, Sphinx docs and real WASM workbench."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
from html import escape
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit

from catalog_schema import Catalog
from retry_workers import write_workers
from site_markdown import generate

ROOT = Path(__file__).resolve().parents[1]


class Links(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.links: list[str] = []
        self.ids: set[str] = set()
        self.duplicates: set[str] = set()

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        for key, value in attrs:
            if key == "id" and value:
                if value in self.ids:
                    self.duplicates.add(value)
                self.ids.add(value)
            if key in ("href", "src") and value:
                self.links.append(value)


def check_links(dist: Path) -> None:
    failures = []
    for page in dist.rglob("*.html"):
        parser = Links()
        parser.feed(page.read_text())
        for identifier in sorted(parser.duplicates):
            failures.append(f"{page.relative_to(dist)} repeats id {identifier!r}")
        for link in parser.links:
            parsed = urlsplit(link)
            if parsed.scheme or parsed.netloc or not parsed.path:
                continue
            target = (page.parent / unquote(parsed.path)).resolve()
            if not target.is_relative_to(dist.resolve()):
                failures.append(f"{page.relative_to(dist)} -> {link} escapes static root")
                continue
            if target.is_dir():
                target /= "index.html"
            if not target.is_file():
                failures.append(f"{page.relative_to(dist)} -> {link}")
    if failures:
        raise RuntimeError("Broken local links:\n" + "\n".join(failures))


def landing(catalog: Catalog, revision: str) -> str:
    examples = "\n".join(
        f'<li><a href="workbench/?example={escape(item["id"], quote=True)}"><strong>{escape(item["title"])}</strong><span>{escape(item["description"])}</span></a></li>'
        for item in catalog["examples"]
    )
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="description" content="Find a design failure, replay it, and see what a proposed fix establishes.">
<title>Model Workbench</title><link rel="stylesheet" href="site.css"></head><body>
<header><a class="brand" href="./">Model Workbench</a><nav aria-label="Main"><a href="docs/">Documentation</a><a href="docs/examples/">Examples</a><a href="workbench/">Workbench</a></nav></header>
<main><section class="intro"><h1>You sent a rollback. Which version will run?</h1>
<p>Your device runs V1. You release V2, making a new version available, and tell the device to install it. Then you find a bug and send a rollback, an instruction to return to V1. Both messages arrive. Predict the result before you run the model.</p>
<div class="actions"><a class="primary" href="docs/models/rollback/">Run the Rollback walkthrough</a><a href="workbench/?example=rollback">Open Rollback in Workbench</a></div>
<p class="detail">The Rust checker runs locally in your browser through WebAssembly. Models and artifacts stay on your machine.</p></section>
<section class="workflow"><h2>See the failure. Then try a fix.</h2><div><p>Inspect the order in which the device applies the commands. Replay the same steps with ordered delivery, then check the new design independently. Can a broken delivery worker pass that check?</p><a href="docs/how-to/#rollback-policy-contrast">Compare the delivery policies</a></div></section>
<section><h2>Start with a concrete problem.</h2><ul class="examples">{examples}</ul></section>
<section class="bounds"><h2>Understand what a result establishes.</h2><p>An exhausted check covers the chosen finite model and assumptions. A cutoff leaves the question unresolved. The documentation keeps scope, fairness, representative coverage, and known limits visible.</p><a href="docs/reference/">Read the capability reference →</a></section></main>
<footer><span>Model Workbench · source {escape(revision[:12])}</span><a href="docs/performance/">Performance and profiling</a><a href="LICENSE">License</a><a href="workbench/THIRD-PARTY-NOTICES.txt">Editor notices</a><a href="workbench/notices/rust.txt">Rust dependency notices</a><a href="workbench/notices/rust-stdlib.html">Rust standard-library notices</a><a href="workbench/notices/two-phase-commit/README.txt">Two-phase commit notices</a><a href="notices/documentation/README.txt">Documentation notices</a></footer></body></html>"""


def render_docs(destination: Path) -> None:
    """Run the same strict Sphinx build for preflight and site assembly."""
    ROOT.joinpath("target").mkdir(exist_ok=True)
    with (
        tempfile.TemporaryDirectory(prefix="site-source-", dir=ROOT / "target") as source_dir,
        tempfile.TemporaryDirectory(prefix="site-doctrees-", dir=ROOT / "target") as doctree_dir,
    ):
        source = Path(source_dir)
        shutil.copytree(
            ROOT / "site/docs",
            source,
            dirs_exist_ok=True,
            ignore=shutil.ignore_patterns("__pycache__"),
        )
        write_workers(source)
        shutil.copyfile(
            ROOT / "examples/ordered-request-queue/retry_window.model",
            source / "retry_window.model",
        )
        garden = (ROOT / "examples/outcome-inventory/garden.model").read_bytes()
        (source / "garden.model").write_bytes(garden)
        late = garden.replace(b"when hailPossible", b"when watered and hailPossible").replace(
            b"in HailWithShed expect violation", b"in HailWithShed expect holds"
        )
        (source / "late-hail.model").write_bytes(late)
        shutil.copyfile(ROOT / "examples/delivery-policy/delivery.model", source / "delivery.model")
        shutil.copyfile(
            ROOT / "examples/session-reads/session_reads.model", source / "session_reads.model"
        )
        shutil.copyfile(
            ROOT / "examples/authorization-scale/invitation_reissue.model",
            source / "invitation_reissue.model",
        )
        shutil.copyfile(
            ROOT / "examples/durable-inbox/durable_inbox.model", source / "durable_inbox.model"
        )
        rust_example = ROOT / "examples/rust-conformance"
        shutil.copyfile(rust_example / "mapping.json", source / "rust-effects.json")
        for worker in ("volatile", "repaired"):
            name = f"rust-inbox-{worker}-v1.json"
            shutil.copyfile(rust_example / "regressions" / name, source / name)
        for name in (
            "review-inventory-v1.json",
            "review-inventory-v2.json",
            "review-inventory-v3.json",
            "review-inventory-v4.json",
            "review-verification-v1.json",
            "operation-mapping-v1.json",
            "operation-recording-check-v1.json",
        ):
            shutil.copyfile(ROOT / "schemas" / name, source / name)
        research = (
            (ROOT / "docs/research-catalog.md")
            .read_text()
            .replace("(../examples/", "(../../examples/")
        )
        (source / "research.md").write_text(research)
        subprocess.run(
            [
                "uv",
                "run",
                "--locked",
                "python",
                "-m",
                "sphinx",
                "-W",
                "--keep-going",
                "-b",
                "dirhtml",
                "-d",
                doctree_dir,
                str(source),
                str(destination),
            ],
            cwd=ROOT,
            check=True,
        )


def check_docs() -> None:
    ROOT.joinpath("target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="site-preflight-", dir=ROOT / "target") as output:
        render_docs(Path(output))


def build() -> None:
    ROOT.joinpath("target").mkdir(exist_ok=True)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    subprocess.run(
        ["bash", "mise-tasks/web/build"],
        cwd=ROOT,
        check=True,
        env={**os.environ, "MISE_PROJECT_ROOT": str(ROOT)},
    )
    catalog: Catalog = json.loads((ROOT / "examples/catalog.json").read_text())
    with tempfile.TemporaryDirectory(prefix="site-output-", dir=ROOT / "target") as output_dir:
        output = Path(output_dir)
        render_docs(output / "docs")
        shutil.copytree(ROOT / "target/web", output / "workbench")
        shutil.copytree(ROOT / "target/web/examples", output / "examples")
        bundle = Path("examples/rollback/releases.bundle.json")
        shutil.copyfile(ROOT / bundle, output / bundle)
        shutil.copyfile(ROOT / "semantics.md", output / "semantics.md")
        shutil.copyfile(ROOT / "LICENSE", output / "LICENSE")
        shutil.copytree(ROOT / "licenses/documentation", output / "notices/documentation")
        (output / "index.html").write_text(landing(catalog, revision))
        shutil.copyfile(ROOT / "site/landing.css", output / "site.css")
        generate(output)
        files = {
            str(path.relative_to(output)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(output.rglob("*"))
            if path.is_file()
        }
        (output / "build.json").write_text(
            json.dumps({"revision": revision, "files": files}, indent=2) + "\n"
        )
        check_links(output)
        destination = ROOT / "target/site"
        if destination.exists():
            shutil.rmtree(destination)
        shutil.copytree(output, destination)
    print(f"Static learning site: {ROOT / 'target/site'}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", type=Path)
    mode.add_argument("--docs-only", action="store_true")
    args = parser.parse_args()
    if args.check:
        check_links(args.check.resolve())
    elif args.docs_only:
        check_docs()
    else:
        build()

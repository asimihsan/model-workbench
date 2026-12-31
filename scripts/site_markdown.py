"""Build llms.txt and Markdown from the exact public articles, after MyST expansion."""

import hashlib
import os
import re
from pathlib import Path
from urllib.parse import urlsplit

from bs4 import BeautifulSoup, Tag
from markdown_it import MarkdownIt
from markdownify import MarkdownConverter


def language(pre: Tag) -> str:
    block = pre.find_parent(class_=re.compile("^highlight-"))
    if not block:
        return ""
    return next(
        (
            c.removeprefix("highlight-")
            for c in block.get_attribute_list("class")
            if c and c.startswith("highlight-")
        ),
        "",
    )


def article_markdown(article: Tag) -> str:
    lesson = article.select_one("#rollback-lesson")
    if lesson:
        explanation = BeautifulSoup(
            '<p><a href="#rollback-interactive">Run the interactive investigation</a> to replay the failure, check FIFO, find a completed delivery, disable delivery and restore it. The commands below reproduce the checks locally.</p>',
            "html.parser",
        )
        lesson.replace_with(explanation)
    retry = article.select_one("#retry-lab")
    if retry:
        retry.replace_with(
            BeautifulSoup(
                '<p><a href="#can-a-retry-hide-behind-another-request">Run the retry exercise</a> and inspect the queue after each step.</p>',
                "html.parser",
            )
        )
    print_shop = article.select_one("#print-lab")
    if print_shop:
        print_shop.replace_with(
            BeautifulSoup(
                '<p><a href="#print-assumptions">Test the three scheduling rules</a> and replay both stuck orders.</p>',
                "html.parser",
            )
        )
    garden = article.select_one("#garden-lab")
    if garden:
        garden.replace_with(
            BeautifulSoup(
                '<p><a href="#change-when-hail-can-fall">Compare storm timings</a> and replay the dry bed failure.</p>',
                "html.parser",
            )
        )
    invitation = article.select_one("#invitation-lab")
    if invitation:
        invitation.replace_with(
            BeautifulSoup(
                '<p><a href="#check-what-the-service-promises">Compare invitation rules</a> and replay the four traces.</p>',
                "html.parser",
            )
        )
    rust = article.select_one("#rust-lab")
    if rust:
        rust.replace_with(
            BeautifulSoup(
                '<p><a href="#compare-the-two-workers">Check both workers</a> against the same model.</p>',
                "html.parser",
            )
        )
    inbox = article.select_one("#inbox-lab")
    if inbox:
        inbox.replace_with(
            BeautifulSoup(
                '<p><a href="#investigate-a-saved-run-in-the-browser">Check all three recordings</a> and replay the design failure.</p>',
                "html.parser",
            )
        )
    fare = article.select_one("#fare-lab")
    if fare:
        fare.replace_with(
            BeautifulSoup(
                '<p><a href="#test-your-prediction">Open the transit card editor</a> to check and replay your changes.</p>',
                "html.parser",
            )
        )
    bundle = article.select_one("#bundle-lab")
    if bundle:
        link = BeautifulSoup(
            '<p><a href="#can-you-reuse-a-trace-after-adding-a-release">Run the shared release exercise</a> to compare both versions.</p>',
            "html.parser",
        )
        bundle.replace_with(link)
    for element in article.select("script, style, [hidden], .headerlink, button, textarea"):
        element.decompose()
    for element in article.select("summary, .caption-text"):
        element.name = "h3"
    for pre in article.select("pre"):
        # Pygments wraps tokens in spans. Preserve the exact executable text.
        pre.string = pre.get_text()
    for link in article.select("a[href]"):
        href = str(link["href"])
        url = urlsplit(href)
        if href.startswith("#"):
            link["href"] = "./" + href
        elif (
            not url.scheme
            and not url.netloc
            and not url.query
            and not url.fragment
            and href.endswith("/")
            and "workbench/" not in href
        ):
            link["href"] = href + "index.md"
    for adjacent in article.select(".actions a + a"):
        adjacent.insert_before(" · ")
    for element in article.select("a > span"):
        if element.find_previous_sibling():
            element.insert_before(" — ")
    renderer = MarkdownConverter(heading_style="ATX", bullets="-", code_language_callback=language)
    result = renderer.convert_soup(article).strip() + "\n"
    if not result.startswith("# ") or "rollback-exercise" in result:
        raise ValueError(f"Malformed article {result[:80]}")
    expected = [
        pre.get_text().strip("\n") for pre in article.select("pre") if pre.get_text().strip()
    ]
    tokens = MarkdownIt().enable("table").parse(result)
    actual = [t.content.strip("\n") for t in tokens if t.type in ("fence", "code_block")]
    if actual != expected:
        raise ValueError(f"Lost or changed a code block in {result.splitlines()[0]}")
    return result


def generate(root: Path) -> None:
    groups: dict[str, list[tuple[str, str]]] = {
        "Start here": [("Browser workbench", "workbench/index.md")],
        "Tutorials": [],
        "Guides and explanations": [],
        "Model walkthroughs": [],
        "Reference": [("Draft semantics", "semantics.md")],
    }
    home = BeautifulSoup(
        (root / "docs/index.html").read_bytes(), "html.parser", from_encoding="utf-8"
    )
    sections = {}
    for tree in home.select("article .toctree-wrapper"):
        caption = tree.select_one(".caption-text")
        if caption:
            for item in tree.select("li.toctree-l1 > a"):
                sections["docs/" + str(item["href"])] = caption.get_text()
    for page in [root / "index.html", *sorted((root / "docs").rglob("index.html"))]:
        if page.parent in (root / "docs/search", root / "docs/genindex"):
            continue
        html = page.read_text()
        soup = BeautifulSoup(html, "html.parser")
        route = page.parent.relative_to(root).as_posix() + "/"
        article = soup.select_one("main" if page.parent == root else "article")
        if article is None:
            raise ValueError(f"No article at {route}")
        body = article_markdown(article)
        target = page.with_suffix(".md")
        target.write_text(body)
        title = body.splitlines()[0][2:].replace("[", r"\[").replace("]", r"\]")
        group = sections.get(route, "Guides and explanations")
        if page.parent in (root, root / "docs"):
            group = "Start here"
        elif route.startswith("docs/models/"):
            group = "Model walkthroughs"
        groups.setdefault(group, []).append((title, target.relative_to(root).as_posix()))
        digest = hashlib.sha256(body.encode()).hexdigest()
        index = os.path.relpath(root / "llms.txt", page.parent)
        head = (
            f'<link rel="alternate" type="text/markdown" href="index.md" data-sha256="{digest}">'
            f'<link rel="describedby" href="{index}">'
        )
        if html.count("</head>") != 1:
            raise ValueError(f"Missing page head at {route}")
        if page.parent != root:
            controls = (
                '<div class="page-copy"><a href="index.md">View Markdown</a>'
                '<button type="button" hidden>Copy to Markdown</button>'
                '<span role="status"></span></div>'
            )
            html = html.replace("</h1>", "</h1>" + controls, 1)
        page.write_text(html.replace("</head>", head + "</head>"))
    lines = [
        "# Model Workbench",
        "",
        "> Check a finite design, replay a failure and compare repairs.",
        "",
        "A cutoff leaves the question open. Replay verifies one execution. Check each repair independently.",
    ]
    for group, entries in groups.items():
        if entries:
            lines.extend(["", f"## {group}", ""])
            lines.extend(f"- [{name}]({path})" for name, path in entries)
    (root / "llms.txt").write_text("\n".join(lines) + "\n")

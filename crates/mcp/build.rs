// SPDX-License-Identifier: MPL-2.0

//! Embed published documentation sources and the browser's checked example catalog.

use std::{
    env, fs,
    io::{BufWriter, Write},
    path::{Component, Path, PathBuf},
};

const SITE: &str = "https://modelworkbench.dev";
const MAX_SECTION_BYTES: usize = 12 * 1024;

fn main() {
    let root = Path::new("../..");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let mut output = BufWriter::new(fs::File::create(out.join("documents.rs")).unwrap());
    writeln!(output, "&[").unwrap();
    let catalog: serde_json::Value =
        serde_json::from_str(&read(&root.join("examples/catalog.json"))).unwrap();
    assert_eq!(catalog["version"], 1);
    let examples = catalog["examples"].as_array().unwrap();
    let source_limit = read(&root.join("source-limit.bytes"))
        .trim()
        .parse::<usize>()
        .unwrap()
        / 1024;
    for folder in ["site/docs", "site/docs/models"] {
        let directory = root.join(folder);
        println!("cargo::rerun-if-changed={}", directory.display());
        let mut paths: Vec<_> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
            .collect();
        paths.sort_unstable();
        for path in paths {
            let route = path
                .strip_prefix(root.join("site/docs"))
                .unwrap()
                .with_extension("");
            let route = route
                .components()
                .map(|part| part.as_os_str().to_str().unwrap())
                .collect::<Vec<_>>()
                .join("/");
            let url = if route == "index" {
                format!("{SITE}/docs/")
            } else {
                format!("{SITE}/docs/{route}/")
            };
            let markdown =
                read(&path).replace("{{ source_limit }}", &format!("{source_limit} KiB"));
            sections(
                &mut output,
                &format!("docs/{route}"),
                &url,
                &markdown,
                examples,
            );
        }
    }
    sections(
        &mut output,
        "reference/semantics",
        &format!("{SITE}/semantics.md"),
        &read(&root.join("semantics.md")),
        examples,
    );

    for example in examples {
        let id = example["id"].as_str().unwrap();
        assert!(
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        );
        let source = Path::new(example["source"].as_str().unwrap());
        assert!(
            source.starts_with("examples") && source.extension().is_some_and(|ext| ext == "model")
        );
        assert!(
            source
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        );
        let path = root.join(source);
        assert!(
            path.canonicalize()
                .unwrap()
                .starts_with(root.join("examples").canonicalize().unwrap())
        );
        let title = format!(
            "{} — exact model source",
            example["title"].as_str().unwrap()
        );
        emit(
            &mut output,
            [
                &format!("example/{id}"),
                &title,
                &format!("{SITE}/docs/models/{id}/"),
                &read(&path),
                "model/source",
                example["description"].as_str().unwrap(),
                example["scenario"].as_str().unwrap(),
                example["property"].as_str().unwrap(),
            ],
        );
    }

    for (id, path, title, page) in [
        (
            "publishing",
            "examples/structural-proof/publishing.model",
            "Reference: publishing requires staging",
            "structural-evidence",
        ),
        (
            "startup-pair",
            "site/docs/startup-pair.model",
            "Tutorial: two-service startup",
            "tutorial",
        ),
        (
            "backup-reconnect",
            "site/docs/backup-reconnect.model",
            "Tutorial: reconnect before backup",
            "tutorial",
        ),
        (
            "backup-upload",
            "site/docs/backup-upload.model",
            "Tutorial: backup upload",
            "tutorial",
        ),
        (
            "top-up",
            "site/docs/_static/top-up.model",
            "Tutorial: transit card top-up",
            "top-up",
        ),
        (
            "ben-or-schedules",
            "examples/ben-or/two_round_schedules.model",
            "Tutorial: Ben-Or two-round schedules",
            "ben-or-tutorial",
        ),
    ] {
        emit(
            &mut output,
            [
                &format!("tutorial-source/{id}"),
                &format!("{title} — exact model source"),
                &format!("{SITE}/docs/{page}/"),
                &read(&root.join(path)),
                "model/source",
                "",
                "",
                "",
            ],
        );
    }

    for (file, label) in [
        ("SKILL.md", "Model checking with Workbench"),
        ("references/outcomes.md", "Modeling outcomes"),
        ("references/verification.md", "Checking the claim"),
        ("references/review.md", "Evidence for review"),
    ] {
        let source = format!("skills/model-checking/{file}");
        emit(
            &mut output,
            [
                &format!("skill/model-checking/{file}"),
                label,
                &format!("https://github.com/asimihsan/model-workbench/blob/main/{source}"),
                &read(&root.join(source)),
                "text/markdown",
                "",
                "",
                "",
            ],
        );
    }
    writeln!(output, "]").unwrap();
    output.flush().unwrap();
}

fn read(path: &Path) -> String {
    println!("cargo::rerun-if-changed={}", path.display());
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn emit(output: &mut impl Write, fields: [&str; 8]) {
    let [id, title, url, text, kind, keywords, scenario, property] = fields;
    writeln!(
        output,
        "Document {{ id: {id:?}, title: {title:?}, url: {url:?}, text: {text:?}, kind: {kind:?}, keywords: {keywords:?}, scenario: {scenario:?}, property: {property:?} }},",
    )
    .unwrap();
}

fn sections(
    output: &mut impl Write,
    page: &str,
    url: &str,
    markdown: &str,
    examples: &[serde_json::Value],
) {
    let title = markdown
        .lines()
        .find_map(|line| line.strip_prefix("# "))
        .unwrap_or(page);
    let mut heading = title;
    let mut body = String::new();
    let mut index = 0;
    let mut fence = None;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let fence_width = trimmed
            .bytes()
            .take_while(|b| *b == b'`' || *b == b'~')
            .count();
        if fence_width >= 3 {
            let marker = trimmed.as_bytes()[0];
            let tail = trimmed[fence_width..].trim();
            match fence {
                Some((expected, minimum, _))
                    if marker == expected && fence_width >= minimum && tail.is_empty() =>
                {
                    if !matches!(fence, Some((_, _, true))) {
                        body.push_str(line);
                    }
                    fence = None;
                    continue;
                }
                None => {
                    let replacement = directive(tail, url, examples);
                    let skip = tail.starts_with("{raw}")
                        || tail.starts_with("{toctree}")
                        || replacement.is_some();
                    if let Some(text) = replacement {
                        body.push_str(&text);
                    }
                    fence = Some((marker, fence_width, skip));
                }
                _ => {}
            }
        }
        if matches!(fence, Some((_, _, true))) {
            continue;
        }
        if fence.is_none()
            && let Some(next) = line
                .strip_prefix("## ")
                .or_else(|| line.strip_prefix("### "))
        {
            section(output, page, url, title, heading, &mut index, &body);
            body.clear();
            heading = next.trim();
        }
        body.push_str(line);
    }
    section(output, page, url, title, heading, &mut index, &body);
}

fn directive(tag: &str, url: &str, examples: &[serde_json::Value]) -> Option<String> {
    if tag == "{workbench-catalog}" || tag == "{workbench-examples}" {
        return Some(
            examples
                .iter()
                .map(|example| {
                    format!(
                        "- {} — {}. Fetch `example/{}` for the exact model.\n",
                        example["title"].as_str().unwrap(),
                        example["description"].as_str().unwrap(),
                        example["id"].as_str().unwrap(),
                    )
                })
                .collect(),
        );
    }
    if let Some(id) = tag
        .strip_prefix("{workbench-examples} ")
        .or_else(|| tag.strip_prefix("{workbench-annotated} "))
    {
        let example = examples
            .iter()
            .find(|example| example["id"] == id)
            .expect("documented catalog example");
        let guide = &example["guide"];
        let mut text = format!(
            "{}\n\nFetch `example/{id}` for the exact runnable model.\n",
            guide["purpose"].as_str().unwrap_or_default(),
        );
        for (key, heading) in [
            ("state", "State"),
            ("actions", "Actions"),
            ("assumptions", "Assumptions"),
            ("nonclaims", "Limits of the claim"),
        ] {
            if let Some(items) = guide[key].as_array() {
                text.push_str(&format!("\n**{heading}**\n\n"));
                for item in items {
                    text.push_str(&format!("- {}\n", item.as_str().unwrap()));
                }
            }
        }
        return Some(text);
    }
    if tag.starts_with("{workbench-tutorial} ") {
        return Some(format!(
            "See the [rendered tutorial]({url}) for the generated command sequence.\n"
        ));
    }
    if let Some(path) = tag.strip_prefix("{literalinclude} ") {
        let id = match path {
            "startup-pair.model" => "startup-pair",
            "_static/top-up.model" => "top-up",
            "../../examples/structural-proof/publishing.model" => "publishing",
            _ => {
                return Some(format!(
                    "See the [rendered documentation]({url}) for the included source.\n"
                ));
            }
        };
        return Some(format!(
            "Fetch `tutorial-source/{id}` for the exact included model.\n"
        ));
    }
    None
}

fn section(
    output: &mut impl Write,
    page: &str,
    url: &str,
    title: &str,
    heading: &str,
    index: &mut usize,
    body: &str,
) {
    let mut body = body.trim();
    let label = if heading == title {
        title.to_owned()
    } else {
        format!("{title} — {heading}")
    };
    while !body.is_empty() {
        let end = if body.len() <= MAX_SECTION_BYTES {
            body.len()
        } else {
            let boundary = body.floor_char_boundary(MAX_SECTION_BYTES);
            body[..boundary]
                .rfind("\n\n")
                .or_else(|| body[..boundary].rfind('\n'))
                .filter(|cut| *cut > 0)
                .unwrap_or(boundary)
        };
        let (chunk, rest) = body.split_at(end);
        *index += 1;
        emit(
            output,
            [
                &format!("{page}/{index}"),
                &label,
                url,
                chunk.trim(),
                "text/markdown",
                "",
                "",
                "",
            ],
        );
        body = rest.trim_start();
    }
}

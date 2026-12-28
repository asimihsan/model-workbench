use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use model_workbench_syntax::{Node, SyntaxNode};
use sha2::{Digest, Sha256};

use crate::{
    Diagnostic, DiagnosticKind, Document, SOURCE_BYTE_LIMIT, elaborate::Elaboration, lower_hex,
    prepare,
};

const MAX_SOURCES: usize = 32;
const MAX_ID_BYTES: usize = 64;

/// Maximum encoded size accepted by the standalone bundle command.
pub const BUNDLE_MANIFEST_BYTE_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Debug, serde::Deserialize)]
enum Schema {
    #[serde(rename = "model-workbench/source-bundle/v1")]
    V1,
}

/// Text sources supplied as data, without implicit file or network access.
#[derive(Debug)]
pub struct BundleManifest {
    sources: Vec<BundleSource>,
}

impl BundleManifest {
    /// Decode the versioned manifest with its standalone size limit.
    pub fn decode(bytes: &[u8]) -> Result<Self, Diagnostic> {
        if bytes.len() > BUNDLE_MANIFEST_BYTE_LIMIT {
            return Err(cutoff("source bundle manifest exceeds its byte limit"));
        }
        let crate::strict_json::Strict(value) = serde_json::from_slice(bytes)
            .map_err(|error| input(format!("invalid source bundle: {error}")))?;
        Self::from_json(value)
    }

    pub(crate) fn from_json(value: serde_json::Value) -> Result<Self, Diagnostic> {
        let schema = value.get("schema").and_then(serde_json::Value::as_str);
        let sources = value.get("sources").and_then(serde_json::Value::as_array);
        if schema.is_none()
            || !sources.is_some_and(|sources| sources.iter().all(|source| source.is_object()))
        {
            return Err(input("source bundle and its sources must use JSON records"));
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct ManifestRecord {
            #[serde(rename = "schema")]
            _schema: Schema,
            sources: Vec<BundleSource>,
        }

        let manifest: ManifestRecord = serde_json::from_value(value)
            .map_err(|error| input(format!("invalid source bundle: {error}")))?;
        Ok(Self {
            sources: manifest.sources,
        })
    }

    pub fn resolve(&self, entry: &str) -> Result<BundledModel, Diagnostic> {
        bundle_model(entry, &self.sources)
    }
}

/// A named model source and its explicit dependencies within a bundle.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundleSource {
    pub id: String,
    pub source: String,
    pub requires: Vec<String>,
}

/// A standalone model produced by resolving an entry and its dependencies.
#[derive(Debug)]
pub struct BundledModel {
    source: String,
    spans: Vec<SourceSpan>,
}

#[derive(Debug)]
struct SourceSpan {
    id: String,
    original_start: usize,
    generated: Range<usize>,
}

impl BundledModel {
    /// Use this source with ordinary checks and replay.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Locate a diagnostic wholly within an original model or shared declaration.
    pub fn origin(&self, span: Range<usize>) -> Option<(&str, Range<usize>)> {
        if span.end < span.start {
            return None;
        }
        let mapped = self
            .spans
            .iter()
            .find(|part| part.generated.start <= span.start && span.end <= part.generated.end)?;
        let start = mapped.original_start + (span.start - mapped.generated.start);
        Some((&mapped.id, start..start + span.len()))
    }

    fn copy(&mut self, part: &BundleSource, span: Range<usize>) {
        let start = self.source.len();
        self.source.push_str(&part.source[span.clone()]);
        self.spans.push(SourceSpan {
            id: part.id.clone(),
            original_start: span.start,
            generated: start..self.source.len(),
        });
    }

    fn validate(&self) -> Result<(), Diagnostic> {
        let check = || {
            let document = prepare(&self.source)?;
            Elaboration::read(document.tree.root())?;
            Ok::<_, Diagnostic>(())
        };
        check().map_err(|mut error| {
            if let Some((id, span)) = error.span.clone().and_then(|span| self.origin(span)) {
                error.message = format!("{id}: {}", error.message);
                error.span = Some(span);
            }
            error
        })
    }
}

/// Resolve a bounded set of explicit dependencies. Shared models may declare
/// enums without payloads. Each shared model is inserted once in dependency order with sorted
/// sibling IDs. The standalone source binds the dependency graph and full
/// bytes of each participating model, including its comments.
pub fn bundle_model(entry: &str, sources: &[BundleSource]) -> Result<BundledModel, Diagnostic> {
    if !valid_id(entry) {
        return Err(input("invalid bundle entry ID"));
    }
    let indexed = index(sources)?;
    let mut order = Vec::new();
    visit(
        entry,
        &indexed,
        &mut BTreeSet::new(),
        &mut BTreeSet::new(),
        &mut order,
    )?;
    let identity = order
        .iter()
        .map(|part| {
            let mut dependencies = part.requires.iter().collect::<Vec<_>>();
            dependencies.sort_unstable();
            (
                &part.id,
                dependencies,
                lower_hex(&Sha256::digest(part.source.as_bytes())),
            )
        })
        .collect::<Vec<_>>();
    // The canonical tuple separates the entry ID, each dependency edge, and
    // each text digest. Its only emitted bytes are lowercase hexadecimal.
    let identity = serde_json::to_vec(&(entry, identity))
        .map_err(|error| input(format!("cannot encode bundle identity: {error}")))?;
    let mut output = BundledModel {
        source: format!(
            "// model-workbench bundle v1 {}\n",
            lower_hex(&Sha256::digest(identity))
        ),
        spans: Vec::new(),
    };
    let (root, dependencies) = order
        .split_last()
        .ok_or_else(|| input("missing bundle entry"))?;
    let root_document = parse(root)?;
    let close = root_document
        .tree
        .root()
        .span()
        .and_then(|span| span.end.checked_sub(1))
        .filter(|close| root.source.as_bytes().get(*close) == Some(&b'}'))
        .ok_or_else(|| input("missing closing brace for bundle entry"))?;
    output.copy(root, 0..close);
    for fragment in dependencies {
        let document = parse(fragment)?;
        copy_enums(fragment, &document, &mut output)?;
    }
    output.copy(root, close..root.source.len());
    output.validate()?;
    Ok(output)
}

fn index(sources: &[BundleSource]) -> Result<BTreeMap<&str, &BundleSource>, Diagnostic> {
    if sources.len() > MAX_SOURCES {
        return Err(cutoff(format!("bundle exceeds {MAX_SOURCES} sources")));
    }
    let mut indexed = BTreeMap::new();
    let mut remaining = SOURCE_BYTE_LIMIT;
    for part in sources {
        remaining = remaining
            .checked_sub(part.source.len())
            .ok_or_else(|| cutoff(format!("bundle exceeds {SOURCE_BYTE_LIMIT} source bytes")))?;
        if !valid_id(&part.id) {
            return Err(input(format!("invalid bundle source ID {:?}", part.id)));
        }
        if indexed.insert(part.id.as_str(), part).is_some() {
            return Err(input(format!("duplicate bundle source ID {}", part.id)));
        }
        if part.requires.len() > MAX_SOURCES {
            return Err(cutoff(format!(
                "{} exceeds {MAX_SOURCES} dependencies",
                part.id
            )));
        }
        let mut unique = BTreeSet::new();
        for dependency in &part.requires {
            if !valid_id(dependency) || !unique.insert(dependency) {
                return Err(input(format!(
                    "{} has an invalid or repeated dependency",
                    part.id
                )));
            }
        }
    }
    Ok(indexed)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn visit<'a>(
    id: &str,
    indexed: &BTreeMap<&str, &'a BundleSource>,
    active: &mut BTreeSet<&'a str>,
    finished: &mut BTreeSet<&'a str>,
    order: &mut Vec<&'a BundleSource>,
) -> Result<(), Diagnostic> {
    if finished.contains(id) {
        return Ok(());
    }
    let part = *indexed
        .get(id)
        .ok_or_else(|| input(format!("unknown bundle source {id}")))?;
    if !active.insert(&part.id) {
        return Err(input(format!("bundle dependency cycle through {id}")));
    }
    let mut dependencies = part.requires.iter().map(String::as_str).collect::<Vec<_>>();
    dependencies.sort_unstable();
    for dependency in dependencies {
        visit(dependency, indexed, active, finished, order)?;
    }
    active.remove(id);
    finished.insert(&part.id);
    order.push(part);
    Ok(())
}

fn parse(part: &BundleSource) -> Result<Document, Diagnostic> {
    prepare(&part.source).map_err(|mut error| {
        error.message = format!("{}: {}", part.id, error.message);
        error
    })
}

fn copy_enums(
    part: &BundleSource,
    document: &Document,
    output: &mut BundledModel,
) -> Result<(), Diagnostic> {
    let mut declarations = document.tree.root().children().at(2);
    while let Some(declaration) = declarations.children().first() {
        let span = declaration
            .span()
            .ok_or_else(|| input("missing shared declaration span"))?;
        if !matches!(
            declaration.children().first().map(Node::syntax),
            Some(SyntaxNode::Token { kind: "enum", .. })
        ) {
            return Err(Diagnostic {
                kind: DiagnosticKind::Input,
                message: format!("{}: shared sources can declare enums", part.id),
                span: Some(span),
            });
        }
        check_variants(part, declaration.children().at(2))?;
        output.source.push('\n');
        output.copy(part, span);
        let Some(rest) = declarations.children().get(1) else {
            break;
        };
        declarations = rest;
    }
    output.source.push('\n');
    Ok(())
}

fn check_variants(part: &BundleSource, mut variants: Node<'_>) -> Result<(), Diagnostic> {
    while let Some(variant) = variants.children().first() {
        if variant.children().get(1).is_some() {
            return Err(Diagnostic {
                kind: DiagnosticKind::Input,
                message: format!("{}: shared enum variants cannot have payloads", part.id),
                span: variant.span(),
            });
        }
        let Some(rest) = variants.children().get(1) else {
            break;
        };
        variants = rest;
    }
    Ok(())
}

fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}

fn cutoff(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Cutoff, message)
}

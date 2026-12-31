//! Transport for a saved source-bound configuration.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{Instance, strict_json::binding_shapes};

/// Maximum size of a saved configuration artifact.
pub const INSTANCE_BYTE_LIMIT: usize = 16 * 1024 * 1024;

/// A versioned configuration payload with its integrity digest.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ConfigurationArtifact {
    pub version: u32,
    pub sha256: String,
    pub payload: ConfigurationPayload,
}

/// Complete assignment and its provenance. Semantic admission is a separate check.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ConfigurationPayload {
    pub source_sha256: String,
    pub model: String,
    pub origin_scenario: String,
    pub instance: Instance,
}

// A configuration returned by enumeration and its optional published file.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Configuration {
    pub artifact: ConfigurationArtifact,
    pub file: Option<String>,
}

pub(crate) fn configuration_page_shapes(configurations: &serde_json::Value, limit: usize) -> bool {
    configurations.as_array().is_some_and(|rows| {
        rows.len() <= limit
            && rows.iter().all(|entry| {
                let artifact = &entry["artifact"];
                let payload = &artifact["payload"];
                let instance = &payload["instance"];
                entry.is_object()
                    && artifact.is_object()
                    && payload.is_object()
                    && instance.is_object()
                    && instance["scope"].is_object()
                    && binding_shapes(&instance["bindings"])
            })
    })
}

pub(crate) fn valid_configuration_page(rows: &[Configuration], scenario: &str) -> bool {
    if let Some(first) = rows.first() {
        let origin = &first.artifact.payload;
        if !valid_digest(&origin.source_sha256) {
            return false;
        }
        let binding_names: BTreeSet<_> = origin
            .instance
            .bindings
            .iter()
            .map(|binding| binding.name.as_str())
            .collect();
        let mut digests = BTreeSet::new();
        let mut assignments = BTreeSet::new();
        for (index, row) in rows.iter().enumerate() {
            let payload = &row.artifact.payload;
            let bindings: BTreeMap<_, _> = payload
                .instance
                .bindings
                .iter()
                .map(|binding| (binding.name.as_str(), &binding.value))
                .collect();
            if row.artifact.version != 1
                || payload.model != origin.model
                || payload.source_sha256 != origin.source_sha256
                || payload.origin_scenario != scenario
                || payload.instance.scope != origin.instance.scope
                || !valid_digest(&row.artifact.sha256)
                || !digests.insert(row.artifact.sha256.as_str())
                || bindings.len() != payload.instance.bindings.len()
                || !bindings.keys().copied().eq(binding_names.iter().copied())
                || !assignments.insert(bindings)
                || row.file.is_some() != first.file.is_some()
                || row
                    .file
                    .as_ref()
                    .is_some_and(|file| *file != format!("instance-{:03}.json", index + 1))
            {
                return false;
            }
        }
    }
    true
}

pub(crate) fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl ConfigurationArtifact {
    /// Read a saved configuration. Accept formatting and object field order
    /// changes, but reject duplicate keys and positional records. The caller
    /// must check the digest, source identity and model-specific admission.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > INSTANCE_BYTE_LIMIT {
            return None;
        }
        let crate::strict_json::Strict(value) = serde_json::from_slice(bytes).ok()?;
        let instance = &value["payload"]["instance"];
        if !instance["scope"].is_object() || !binding_shapes(&instance["bindings"]) {
            return None;
        }
        let artifact: Self = serde_json::from_value(value).ok()?;
        artifact.valid_shape().then_some(artifact)
    }

    /// Require the exact compact representation emitted by ordinary checks.
    /// As with [Self::read], digest and admission checks remain separate.
    pub fn read_canonical(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > INSTANCE_BYTE_LIMIT {
            return None;
        }
        let artifact: Self = serde_json::from_slice(bytes).ok()?;
        (artifact.valid_shape() && serde_json::to_vec(&artifact).ok()? == bytes).then_some(artifact)
    }

    fn valid_shape(&self) -> bool {
        let instance = &self.payload.instance;
        let mut scope = BTreeMap::new();
        for (sort, atoms) in &instance.scope {
            let mut seen = BTreeSet::new();
            if sort.is_empty()
                || atoms.iter().enumerate().any(|(index, a)| {
                    a.is_empty()
                        || !seen.insert(a.as_str())
                        || a.starts_with('@') && a != &format!("@{sort}#{index}")
                })
            {
                return false;
            }
            scope.insert(sort.as_str(), seen);
        }
        let mut names = BTreeSet::new();
        self.version == 1
            && valid_digest(&self.sha256)
            && valid_digest(&self.payload.source_sha256)
            && !self.payload.model.is_empty()
            && !self.payload.origin_scenario.is_empty()
            && instance.bindings.iter().all(|binding| {
                !binding.name.is_empty()
                    && names.insert(&binding.name)
                    && canonical_value(&binding.value, &scope, 1, &mut 4096)
            })
    }
}

fn canonical_value(
    value: &crate::Value,
    scope: &BTreeMap<&str, BTreeSet<&str>>,
    depth: usize,
    remaining: &mut usize,
) -> bool {
    use crate::Value;
    // Match the engine's per-binding materialization and nesting limits.
    if depth > 32 || *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    let mut child = |v: &Value| canonical_value(v, scope, depth + 1, remaining);
    match value {
        Value::Bool(_) | Value::Nat(_) => true,
        Value::Atom(a) => scope
            .get(a.sort.as_str())
            .is_some_and(|names| names.contains(a.name.as_str())),
        Value::Seq(items) | Value::Record(items) => items.iter().all(child),
        Value::Set(items) => items.is_sorted_by(|a, b| a < b) && items.iter().all(child),
        Value::Map(items) => {
            items.is_sorted_by(|a, b| a.0 < b.0) && items.iter().all(|(k, v)| child(k) && child(v))
        }
    }
}

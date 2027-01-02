// SPDX-License-Identifier: MPL-2.0

//! Read-only search and fetch over the documentation bundled with this binary.

use rmcp::{
    ErrorData,
    handler::server::wrapper::{Json, Parameters},
    tool, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Workbench;

const MAX_QUERY_BYTES: usize = 512;
const MAX_HITS: usize = 8;

struct Document {
    id: &'static str,
    title: &'static str,
    url: &'static str,
    text: &'static str,
    kind: &'static str,
    keywords: &'static str,
    scenario: &'static str,
    property: &'static str,
}

static DOCUMENTS: &[Document] = include!(concat!(env!("OUT_DIR"), "/documents.rs"));

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Query {
    /// Keywords, example ID, DSL term or question about using Model Workbench.
    #[schemars(length(min = 1, max = 512))]
    query: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Fetch {
    /// Stable document or example source ID returned by search.
    #[schemars(length(min = 1, max = 256))]
    id: String,
}

#[derive(Serialize, JsonSchema)]
struct Match {
    id: &'static str,
    title: &'static str,
    url: &'static str,
}

#[derive(Serialize, JsonSchema)]
struct SearchResult {
    results: Vec<Match>,
}

#[derive(Serialize, JsonSchema)]
struct FetchResult {
    id: &'static str,
    title: &'static str,
    text: &'static str,
    url: &'static str,
    metadata: Metadata,
}

#[derive(Serialize, JsonSchema)]
struct Metadata {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    scenario: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    property: Option<&'static str>,
}

#[tool_router(router = docs_router, vis = "pub(super)")]
impl Workbench {
    #[tool(
        description = "Search Model Workbench tutorials, the language reference and exact runnable example models. Use before writing unfamiliar DSL or choosing an example. Fetch a result by ID.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn search(
        &self,
        Parameters(input): Parameters<Query>,
    ) -> Result<Json<SearchResult>, ErrorData> {
        if input.query.len() > MAX_QUERY_BYTES || input.query.trim().is_empty() {
            return Err(ErrorData::invalid_params(
                "Supply a nonempty query of at most 512 UTF-8 bytes.",
                None,
            ));
        }
        Ok(Json(SearchResult {
            results: search(&input.query),
        }))
    }

    #[tool(
        description = "Fetch one Model Workbench documentation section or exact runnable model source from a search result. For model/source, pass text unchanged as source to model_workbench_describe, then select a declared check.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn fetch(&self, Parameters(input): Parameters<Fetch>) -> Result<Json<FetchResult>, ErrorData> {
        let document = DOCUMENTS
            .iter()
            .find(|document| document.id == input.id)
            .ok_or_else(|| {
                ErrorData::invalid_params("Unknown document ID. Use search to find an ID.", None)
            })?;
        Ok(Json(FetchResult {
            id: document.id,
            title: document.title,
            text: document.text,
            url: document.url,
            metadata: Metadata {
                kind: document.kind,
                scenario: (!document.scenario.is_empty()).then_some(document.scenario),
                property: (!document.property.is_empty()).then_some(document.property),
            },
        }))
    }
}

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
}

fn search(query: &str) -> Vec<Match> {
    let query = query.to_lowercase();
    let mut terms: Vec<_> = tokens(&query)
        .filter(|word| {
            word.len() > 1
                && !matches!(
                    *word,
                    "a" | "an"
                        | "and"
                        | "can"
                        | "for"
                        | "how"
                        | "in"
                        | "is"
                        | "of"
                        | "the"
                        | "to"
                        | "use"
                        | "what"
                        | "with"
                )
        })
        .collect();
    terms.sort_unstable();
    terms.dedup();
    let mut matches: Vec<_> = DOCUMENTS
        .iter()
        .filter_map(|document| {
            let id = document.id.to_lowercase();
            let title = document.title.to_lowercase();
            let text = document.text.to_lowercase();
            let keywords = format!(
                "{} {} {}",
                document.keywords, document.scenario, document.property
            )
            .to_lowercase();
            let mut weights = vec![0u8; terms.len()];
            for (field, weight) in [(&text, 1), (&keywords, 4), (&title, 6), (&id, 7)] {
                for word in tokens(field) {
                    if let Ok(index) = terms.binary_search(&word) {
                        weights[index] = weight;
                    }
                }
            }
            let matching = weights.iter().filter(|weight| **weight > 0).count();
            let mut score: usize = weights.iter().map(|weight| usize::from(*weight)).sum();
            if matching == 0 {
                return None;
            }
            if document.id.strip_prefix("example/") == Some(query.trim())
                || document.id == query.trim()
            {
                score += 40;
            }
            Some((score + matching * 2, document))
        })
        .collect();
    matches
        .sort_unstable_by(|(a, first), (b, second)| b.cmp(a).then_with(|| first.id.cmp(second.id)));
    matches
        .into_iter()
        .take(MAX_HITS)
        .map(|(_, document)| Match {
            id: document.id,
            title: document.title,
            url: document.url,
        })
        .collect()
}

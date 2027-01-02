// SPDX-License-Identifier: MPL-2.0

//! The released public skill and its exact relative reference files.

use std::sync::LazyLock;

use rmcp::{
    ErrorData,
    model::{
        CacheScope, GetSkillResult, ListResourcesResult, ListSkillsResult, ReadResourceResult,
        Resource, ResourceContents, Skill, SkillFrontmatter, SkillResource, SkillResources,
    },
};

const URI: &str = "skill://model-checking/SKILL.md";
const TTL_MS: u64 = 300_000;
const MARKDOWN: &str = "text/markdown";

const FILES: &[(&str, &str)] = &[
    (URI, include_str!("../../../skills/model-checking/SKILL.md")),
    (
        "skill://model-checking/references/outcomes.md",
        include_str!("../../../skills/model-checking/references/outcomes.md"),
    ),
    (
        "skill://model-checking/references/verification.md",
        include_str!("../../../skills/model-checking/references/verification.md"),
    ),
    (
        "skill://model-checking/references/review.md",
        include_str!("../../../skills/model-checking/references/review.md"),
    ),
];

static ENTRY: LazyLock<Skill> = LazyLock::new(|| {
    let frontmatter = FILES[0]
        .1
        .strip_prefix("---\n")
        .and_then(|text| text.split_once("\n---\n"))
        .expect("public model-checking skill has YAML frontmatter")
        .0;
    let mut fields = frontmatter.lines();
    let name = fields
        .next()
        .and_then(|line| line.strip_prefix("name: "))
        .expect("skill name");
    let description = fields
        .next()
        .and_then(|line| line.strip_prefix("description: "))
        .expect("skill description");
    assert!(
        fields.next().is_none(),
        "update the skill frontmatter reader if adding fields"
    );
    let files = FILES
        .iter()
        .map(|(uri, text)| SkillResource::from_bytes(*uri, text.as_bytes()))
        .collect();
    let skill = Skill::new(
        URI,
        SkillFrontmatter::new(name, description),
        SkillResources::Files(files),
    );
    skill.validate().expect("embedded skill manifest is valid");
    skill
});

pub fn list() -> ListSkillsResult {
    ListSkillsResult::with_all_items(vec![ENTRY.clone()])
        .with_ttl_ms(TTL_MS)
        .with_cache_scope(CacheScope::Public)
}

pub fn get(uri: &str) -> Result<GetSkillResult, ErrorData> {
    if uri != URI {
        return Err(ErrorData::invalid_params("Unknown skill URI.", None));
    }
    Ok(GetSkillResult::new(ENTRY.clone())
        .with_ttl_ms(TTL_MS)
        .with_cache_scope(CacheScope::Public))
}

pub fn resources() -> ListResourcesResult {
    ListResourcesResult::with_all_items(
        FILES
            .iter()
            .map(|(uri, _)| {
                Resource::new(*uri, uri.trim_start_matches("skill://")).with_mime_type(MARKDOWN)
            })
            .collect(),
    )
    .with_ttl_ms(TTL_MS)
    .with_cache_scope(CacheScope::Public)
}

pub fn read(uri: &str) -> Result<ReadResourceResult, ErrorData> {
    let (_, text) = FILES
        .iter()
        .find(|(known, _)| *known == uri)
        .ok_or_else(|| ErrorData::resource_not_found("Unknown resource URI.", None))?;
    Ok(ReadResourceResult::new(vec![
        ResourceContents::text(*text, uri).with_mime_type(MARKDOWN),
    ])
    .with_ttl_ms(TTL_MS)
    .with_cache_scope(CacheScope::Public))
}

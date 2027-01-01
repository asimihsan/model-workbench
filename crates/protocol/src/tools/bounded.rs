//! Length and work budgets at the public tool boundary.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::browser_trim_whitespace;
use crate::WorkUnits;

pub(super) type QueryName = Text<65_536>;

#[derive(Debug, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub(super) struct Text<const MAX_BYTES: usize>(String);

impl<const MAX_BYTES: usize> Text<MAX_BYTES> {
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const MAX_BYTES: usize> TryFrom<String> for Text<MAX_BYTES> {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text.len() > MAX_BYTES {
            return Err("text exceeds the tool's UTF-8 byte limit");
        }
        if text.chars().all(browser_trim_whitespace) {
            return Err("tool arguments must contain non-whitespace text");
        }
        Ok(Self(text))
    }
}

#[cfg(feature = "report-schema")]
impl<const MAX_BYTES: usize> schemars::JsonSchema for Text<MAX_BYTES> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        format!("ToolText{MAX_BYTES}").into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "maxLength": MAX_BYTES,
        })
    }
}

const MAX_WORK: u64 = 5_000_000;

#[derive(Debug, Deserialize, Serialize)]
#[serde(try_from = "WorkUnits")]
pub(super) struct WorkAllowance(WorkUnits);

impl WorkAllowance {
    pub(super) fn units(&self) -> WorkUnits {
        self.0
    }
}

impl TryFrom<WorkUnits> for WorkAllowance {
    type Error = &'static str;

    fn try_from(units: WorkUnits) -> Result<Self, Self::Error> {
        if units.0 > MAX_WORK {
            return Err("work allowance exceeds the tool limit");
        }
        Ok(Self(units))
    }
}

#[cfg(feature = "report-schema")]
impl schemars::JsonSchema for WorkAllowance {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ToolWorkAllowance".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": crate::work_units::unsigned_work_pattern(MAX_WORK),
            "description": format!("Decimal work allowance from 0 through {MAX_WORK}."),
        })
    }
}

/// An ordered list of exact names at a public tool boundary. Distinct by default.
#[derive(Debug, Deserialize, Serialize)]
#[serde(try_from = "Vec<QueryName>")]
pub(super) struct NameList<const MIN: usize, const MAX: usize, const DISTINCT: bool = true>(
    Vec<QueryName>,
);

impl<const MIN: usize, const MAX: usize, const DISTINCT: bool> NameList<MIN, MAX, DISTINCT> {
    pub(super) fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(QueryName::as_str)
    }
}

impl<const MIN: usize, const MAX: usize, const DISTINCT: bool> TryFrom<Vec<QueryName>>
    for NameList<MIN, MAX, DISTINCT>
{
    type Error = &'static str;

    fn try_from(names: Vec<QueryName>) -> Result<Self, Self::Error> {
        if !(MIN..=MAX).contains(&names.len()) {
            return Err("name list length is outside the tool limit");
        }
        if DISTINCT
            && names
                .iter()
                .map(QueryName::as_str)
                .collect::<BTreeSet<_>>()
                .len()
                != names.len()
        {
            return Err("names must be distinct");
        }
        Ok(Self(names))
    }
}

#[cfg(feature = "report-schema")]
impl<const MIN: usize, const MAX: usize, const DISTINCT: bool> schemars::JsonSchema
    for NameList<MIN, MAX, DISTINCT>
{
    fn schema_name() -> std::borrow::Cow<'static, str> {
        let suffix = if DISTINCT { "" } else { "WithRepeats" };
        format!("ToolNameList{MIN}To{MAX}{suffix}").into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut schema = schemars::json_schema!({
            "type": "array",
            "items": <QueryName as schemars::JsonSchema>::json_schema(generator),
            "minItems": MIN,
            "maxItems": MAX,
        });
        if DISTINCT {
            schema.insert("uniqueItems".into(), true.into());
        }
        schema
    }
}

// The strict parser already validated JSON syntax and integer types.
// Check spacing and string escapes without sorting or reconstructing keys.
pub(super) fn compact_spelling(text: &str) -> bool {
    let mut bytes = text.bytes().enumerate();
    while let Some((start, byte)) = bytes.next() {
        if byte.is_ascii_whitespace() {
            return false;
        }
        if byte != b'"' {
            continue;
        }
        let end = loop {
            match bytes.next() {
                Some((index, b'"')) => break index,
                Some((_, b'\\')) => {
                    bytes.next();
                }
                Some(_) => {}
                None => return false,
            }
        };
        let token = &text[start..=end];
        if !serde_json::from_str::<String>(token)
            .and_then(|value| serde_json::to_string(&value))
            .is_ok_and(|canonical| token == canonical)
        {
            return false;
        }
    }
    true
}

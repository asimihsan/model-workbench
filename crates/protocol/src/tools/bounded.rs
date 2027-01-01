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

/// An ordered and distinct list of exact names at a public tool boundary.
#[derive(Debug, Deserialize, Serialize)]
#[serde(try_from = "Vec<QueryName>")]
pub(super) struct NameList<const MIN: usize, const MAX: usize>(Vec<QueryName>);

impl<const MIN: usize, const MAX: usize> NameList<MIN, MAX> {
    pub(super) fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(QueryName::as_str)
    }
}

impl<const MIN: usize, const MAX: usize> TryFrom<Vec<QueryName>> for NameList<MIN, MAX> {
    type Error = &'static str;

    fn try_from(names: Vec<QueryName>) -> Result<Self, Self::Error> {
        if !(MIN..=MAX).contains(&names.len()) {
            return Err("name list length is outside the tool limit");
        }
        if names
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
impl<const MIN: usize, const MAX: usize> schemars::JsonSchema for NameList<MIN, MAX> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        format!("ToolNameList{MIN}To{MAX}").into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "array",
            "items": <QueryName as schemars::JsonSchema>::json_schema(generator),
            "minItems": MIN,
            "maxItems": MAX,
            "uniqueItems": true,
        })
    }
}

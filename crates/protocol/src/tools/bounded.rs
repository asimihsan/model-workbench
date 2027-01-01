//! Length and work budgets at the public tool boundary.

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

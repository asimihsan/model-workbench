//! Portable request for a behavior or fairness comparison.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::check::string_enum;
use crate::{WorkUnits, contrast::v1::Mode, strict_json::Strict};

mod reply;
pub use reply::*;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum ContrastRequest<'a> {
    Contrast(ContrastArguments<'a>),
}

impl<'de> Deserialize<'de> for ContrastRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(mut input) = Strict::deserialize(d)?;
        let fields = input
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a contrast request object"))?;
        if fields
            .remove("operation")
            .as_ref()
            .and_then(serde_json::Value::as_str)
            != Some("contrast")
        {
            return Err(D::Error::custom("expected the contrast operation"));
        }
        ContrastArguments::deserialize(&input)
            .map(Self::Contrast)
            .map_err(D::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ContrastArguments<'a> {
    pub source: Cow<'a, str>,
    #[serde(deserialize_with = "string_enum")]
    pub mode: Mode,
    pub baseline: Cow<'a, str>,
    pub alternative: Cow<'a, str>,
    pub property: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<Cow<'a, str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_trace: Option<Cow<'a, str>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observables: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_limit: Option<WorkUnits>,
}

#[cfg(feature = "report-schema")]
pub(crate) fn reply_schema() -> schemars::Schema {
    super::closed_reply_schema::<ContrastReport<'static>>(&["SelectionInfo", "CheckStatistics"])
}

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<ContrastRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({ "contrast": CONTRAST_PRESENTATION }),
    );
    schema
}

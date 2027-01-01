//! Portable inputs for reduction planning and explicit reduced checks.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{reduction_plan::Request, strict_json::Strict};

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum ReductionRequest<'a> {
    InspectReduction(ReductionArguments<'a>),
    CheckReducedSafety(ReductionArguments<'a>),
}

impl<'de> Deserialize<'de> for ReductionRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(mut input) = Strict::deserialize(d)?;
        let fields = input
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a reduction request object"))?;
        let operation = fields.remove("operation");
        match operation.as_ref().and_then(serde_json::Value::as_str) {
            Some("inspect_reduction") => {
                ReductionArguments::deserialize(&input).map(Self::InspectReduction)
            }
            Some("check_reduced_safety") => {
                ReductionArguments::deserialize(&input).map(Self::CheckReducedSafety)
            }
            _ => return Err(D::Error::custom("expected a reduction operation")),
        }
        .map_err(D::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReductionArguments<'a> {
    pub source: Cow<'a, str>,
    #[serde(deserialize_with = "request_record")]
    pub request: Request<'a>,
}

fn request_record<'de, D: Deserializer<'de>>(d: D) -> Result<Request<'static>, D::Error> {
    let Strict(input) = Strict::deserialize(d)?;
    if !input.is_object()
        || input["classes"]
            .as_array()
            .is_none_or(|classes| classes.iter().any(|class| !class.is_object()))
        || input
            .get("analysis_work_limit")
            .is_some_and(|limit| !limit.is_string())
    {
        return Err(D::Error::custom(
            "expected a reduction request with class records and decimal limits",
        ));
    }
    Request::deserialize(&input).map_err(D::Error::custom)
}

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<ReductionRequest<'static>>();
    let limit = schema
        .as_object_mut()
        .and_then(|schema| schema.get_mut("$defs"))
        .and_then(|defs| defs.pointer_mut("/Request/properties/analysis_work_limit"))
        .expect("reduction analysis allowance schema");
    // A missing allowance uses the search budget. An explicit null is
    // invalid at the gateway. Keep the retained report root independent.
    *limit = serde_json::json!({"$ref": "#/$defs/WorkUnits"});
    schema
}

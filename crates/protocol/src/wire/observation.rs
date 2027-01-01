//! Portable requests and reply roots for static inspection and live coverage.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{WorkUnits, strict_json::Strict};

pub const INSPECT_PROPERTY_PRESENTATION: bool = false;
pub const COVERAGE_PRESENTATION: bool = true;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum ObservationRequest<'a> {
    InspectProperty(ObservationArguments<'a>),
    InvariantCoverage(ObservationArguments<'a>),
    PendingCoverage(ObservationArguments<'a>),
}

impl<'de> Deserialize<'de> for ObservationRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(mut input) = Strict::deserialize(d)?;
        let fields = input
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected an observation request object"))?;
        let operation = fields.remove("operation");
        let arguments = ObservationArguments::deserialize(&input).map_err(D::Error::custom)?;
        match operation.as_ref().and_then(serde_json::Value::as_str) {
            Some("inspect_property") => Ok(Self::InspectProperty(arguments)),
            Some("invariant_coverage") => Ok(Self::InvariantCoverage(arguments)),
            Some("pending_coverage") => Ok(Self::PendingCoverage(arguments)),
            _ => Err(D::Error::custom("expected an observation operation")),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ObservationArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub work_limit: WorkUnits,
}

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<ObservationRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({
            "inspect_property": INSPECT_PROPERTY_PRESENTATION,
            "invariant_coverage": COVERAGE_PRESENTATION,
            "pending_coverage": COVERAGE_PRESENTATION,
        }),
    );
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn property_reply_schema() -> schemars::Schema {
    crate::report_schema::for_serialize::<super::WireReply<crate::property_influence::Report>>()
}

#[cfg(feature = "report-schema")]
pub(crate) fn invariant_reply_schema() -> schemars::Schema {
    crate::report_schema::for_serialize::<super::WireReply<crate::quality::live::Report>>()
}

#[cfg(feature = "report-schema")]
pub(crate) fn pending_reply_schema() -> schemars::Schema {
    crate::report_schema::for_serialize::<super::WireReply<crate::quality::live::PendingReport>>()
}

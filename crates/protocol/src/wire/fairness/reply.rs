use serde::Serialize;

use crate::{
    check::v1::CheckResult,
    fairness::{relaxation, v1},
};

pub const FAIRNESS_PRESENTATION: bool = true;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Comparison<'a> {
    #[serde(rename = "fairness_comparison_v1")]
    Scenarios {
        pin_sha256: Option<String>,
        comparison: v1::Report<'a, CheckResult<'a>>,
    },
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Relaxation {
    #[serde(rename = "fairness_relaxation_v1")]
    SingleEdits {
        relaxation: relaxation::Report,
        #[cfg_attr(
            feature = "report-schema",
            schemars(with = "relaxation::SelectedEvidence")
        )]
        #[serde(skip_serializing_if = "Option::is_none")]
        selected_evidence: Option<relaxation::SelectedEvidence>,
    },
}

#[cfg(feature = "report-schema")]
pub(crate) fn comparison_schema() -> schemars::Schema {
    let mut schema = super::super::closed_reply_schema::<Comparison<'static>>(&[
        "Report",
        "Row",
        "Request",
        "RequestedScenario",
        "Scenario",
        "Setting",
        "Summary",
        "CheckResult",
        "SelectionInfo",
        "CheckStatistics",
        "ExecutionInfo",
        "Engine",
        "DiagnosticReport",
        "Span",
    ]);
    // The archived comparison schema accepts null here. The live producer
    // omits coordinates for ordinary scenario comparisons.
    let coordinates = schema
        .as_object_mut()
        .expect("comparison reply object schema")
        .get_mut("$defs")
        .and_then(|defs| defs.pointer_mut("/RequestedScenario/properties/coordinates/type"))
        .expect("comparison request coordinate type");
    *coordinates = "array".into();
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn inspection_schema() -> schemars::Schema {
    super::super::closed_reply_schema::<v1::Inspection<'static>>(&[
        "Assumptions",
        "AssumptionGroup",
        "Obligation",
        "Span",
    ])
}

#[cfg(feature = "report-schema")]
pub(crate) fn relaxation_schema() -> schemars::Schema {
    super::super::closed_reply_schema::<Relaxation>(&["DiagnosticReport", "Span"])
}

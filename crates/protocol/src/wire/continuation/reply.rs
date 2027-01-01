use serde::Serialize;

use crate::{Step, WorkUnits};

pub const CONTINUATION_PRESENTATION: bool = false;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum ContinuationReport {
    #[serde(rename = "continuation_choices")]
    Choices {
        trace_sha256: String,
        through: u32,
        #[cfg_attr(feature = "report-schema", schemars(length(max = super::CONTINUATION_CHOICE_LIMIT)))]
        choices: Vec<Step>,
        completeness: Completeness,
        work: WorkUnits,
    },
    #[serde(rename = "continuation_check")]
    Check {
        trace_sha256: String,
        through: u32,
        selected: Step,
        #[serde(flatten)]
        result: CheckOutcome,
        work: WorkUnits,
    },
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Completeness {
    Complete,
    Truncated,
    Cutoff,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum CheckOutcome {
    Disabled { failure_trace: () },
    NotYetTriggered { failure_trace: () },
    Discharged { failure_trace: () },
    NoFairFailure { failure_trace: () },
    FairFailure { failure_trace: String },
    Cutoff { failure_trace: () },
}

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<super::ContinuationRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({"continuation": CONTINUATION_PRESENTATION}),
    );
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn reply_schema() -> schemars::Schema {
    use serde_json::Value;

    let mut schema =
        crate::report_schema::for_serialize::<super::super::WireReply<ContinuationReport>>();
    let alternatives = schema
        .as_object_mut()
        .and_then(|schema| schema.get_mut("$defs"))
        .and_then(|defs| defs.pointer_mut("/ContinuationReport/oneOf"))
        .and_then(Value::as_array_mut)
        .expect("continuation report variants");
    let mut check = alternatives.pop().expect("continuation check variant");
    let fields = check.as_object_mut().expect("continuation check record");
    let outcomes = fields.remove("oneOf").expect("continuation check outcomes");
    fields.remove("unevaluatedProperties");
    fields.insert("additionalProperties".into(), false.into());

    // Close each flattened outcome using the binding dialect's object keyword.
    // Keep the outcome and its trace policy in the same derived alternative.
    for outcome in outcomes.as_array().expect("continuation outcome variants") {
        let mut variant = check.clone();
        variant["properties"]
            .as_object_mut()
            .expect("continuation check properties")
            .extend(
                outcome["properties"]
                    .as_object()
                    .expect("outcome properties")
                    .clone(),
            );
        variant["required"]
            .as_array_mut()
            .expect("required continuation check fields")
            .extend(
                outcome["required"]
                    .as_array()
                    .expect("required outcome fields")
                    .iter()
                    .cloned(),
            );
        alternatives.push(variant);
    }
    schema
}

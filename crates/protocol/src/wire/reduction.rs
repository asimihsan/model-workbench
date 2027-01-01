//! Portable inputs for reduction planning and explicit reduced checks.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{reduction_plan::Request, strict_json::Strict};

pub const REDUCTION_PRESENTATION: bool = true;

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
    nonnull_analysis_allowance(&mut schema);
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({
            "inspect_reduction": REDUCTION_PRESENTATION,
            "check_reduced_safety": REDUCTION_PRESENTATION,
        }),
    );
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn plan_reply_schema() -> schemars::Schema {
    let mut schema = super::closed_reply_schema::<crate::reduction_plan::Report<'static>>(&[
        "Engine",
        "DiagnosticReport",
        "Span",
    ]);
    nonnull_analysis_allowance(&mut schema);
    *wire_definition(&mut schema, "/Report/properties/source_sha256") =
        serde_json::json!({"type": "string"});
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn reduced_check_reply_schema() -> schemars::Schema {
    use serde_json::{Value, json};

    let mut schema =
        super::closed_reply_schema::<crate::reduced_safety::portable::Run<'static>>(&[
            "Engine",
            "DiagnosticReport",
            "Span",
        ]);
    nonnull_analysis_allowance(&mut schema);
    for (pointer, reference) in [
        ("/Request/properties/binding_strategy", "BindingStrategy"),
        ("/Request/properties/empty_cache_limits", "EmptyCacheLimits"),
        ("/Report/properties/binding_execution", "BindingExecution"),
        (
            "/Report/properties/empty_cache_execution",
            "EmptyCacheExecution",
        ),
        ("/Report/properties/trace", "Publication"),
    ] {
        *wire_definition(&mut schema, pointer) = json!({"$ref": format!("#/$defs/{reference}")});
    }
    *wire_definition(&mut schema, "/Report/properties/source_sha256") = json!({"type": "string"});
    *wire_definition(&mut schema, "/Request/properties/trace_requested") =
        json!({"type": "boolean", "const": true});
    for branch in wire_definition(&mut schema, "/Publication/oneOf")
        .as_array_mut()
        .expect("trace publication alternatives")
    {
        branch["additionalProperties"] = Value::Bool(false);
    }
    schema
}

#[cfg(feature = "report-schema")]
fn nonnull_analysis_allowance(schema: &mut schemars::Schema) {
    // A missing allowance uses the search budget. Keep the retained
    // report schemas independent of the live gateway.
    *wire_definition(schema, "/Request/properties/analysis_work_limit") =
        serde_json::json!({"$ref": "#/$defs/WorkUnits"});
}

#[cfg(feature = "report-schema")]
fn wire_definition<'a>(
    schema: &'a mut schemars::Schema,
    pointer: &str,
) -> &'a mut serde_json::Value {
    schema
        .as_object_mut()
        .and_then(|schema| schema.get_mut("$defs"))
        .and_then(|defs| defs.pointer_mut(pointer))
        .unwrap_or_else(|| panic!("missing reduction wire schema at {pointer}"))
}

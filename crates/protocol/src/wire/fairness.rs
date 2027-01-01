//! Portable operands for inspecting and comparing fairness assumptions.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{WorkUnits, fairness::relaxation::EvidenceOrdinal, strict_json::Strict};

mod reply;
pub use reply::*;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum FairnessRequest<'a> {
    CompareFairness(CompareFairnessArguments<'a>),
    InspectFairness(InspectFairnessArguments<'a>),
    RelaxFairness(RelaxFairnessArguments<'a>),
}

impl<'de> Deserialize<'de> for FairnessRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(mut input) = Strict::deserialize(d)?;
        let fields = input
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a fairness request object"))?;
        let operation = fields.remove("operation");
        match operation.as_ref().and_then(serde_json::Value::as_str) {
            Some("compare_fairness") => {
                CompareFairnessArguments::deserialize(&input).map(Self::CompareFairness)
            }
            Some("inspect_fairness") => {
                InspectFairnessArguments::deserialize(&input).map(Self::InspectFairness)
            }
            Some("relax_fairness") => {
                RelaxFairnessArguments::deserialize(&input).map(Self::RelaxFairness)
            }
            _ => return Err(D::Error::custom("expected a fairness operation")),
        }
        .map_err(D::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CompareFairnessArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenarios: Vec<String>,
    pub property: Cow<'a, str>,
    pub work_limit: WorkUnits,
    #[cfg_attr(feature = "report-schema", schemars(with = "String"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    pub instance: Option<Cow<'a, str>>,
    #[cfg_attr(feature = "report-schema", schemars(with = "Vec<Vec<u8>>"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    pub coordinates: Option<Vec<Vec<u8>>>,
    #[serde(default = "reuse_by_default")]
    pub reuse_graph: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct InspectFairnessArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub work_limit: WorkUnits,
    #[cfg_attr(feature = "report-schema", schemars(with = "String"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    pub instance: Option<Cow<'a, str>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RelaxFairnessArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub work_limit: WorkUnits,
    #[cfg_attr(feature = "report-schema", schemars(with = "String"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    pub instance: Option<Cow<'a, str>>,
    #[cfg_attr(feature = "report-schema", schemars(with = "EvidenceOrdinal"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    pub evidence_row: Option<EvidenceOrdinal>,
}

fn supplied<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn reuse_by_default() -> bool {
    true
}

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<FairnessRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({
            "compare_fairness": FAIRNESS_PRESENTATION,
            "inspect_fairness": FAIRNESS_PRESENTATION,
            "relax_fairness": FAIRNESS_PRESENTATION,
        }),
    );
    schema
}

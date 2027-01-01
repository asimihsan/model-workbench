//! Bounded inputs for the three public fairness tools.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{NameList, QueryName, Text, WorkAllowance},
};
use crate::{
    fairness::relaxation::EvidenceOrdinal,
    strict_json::Strict,
    wire::fairness::{
        CompareFairnessArguments, FairnessRequest, InspectFairnessArguments, RelaxFairnessArguments,
    },
};

const MAX_SCENARIOS: usize = 64;
const MAX_AXES: usize = 64;
type ScenarioNames = NameList<1, MAX_SCENARIOS, false>;
type Artifact = Text<1_048_576>;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct InspectFairnessToolArguments(InspectFairnessInput);

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct InspectFairnessInput {
    source: ModelSource,
    scenario: QueryName,
    property: QueryName,
    work_limit: WorkAllowance,
    /// Optional configuration artifact as exact JSON text, up to 1 MiB.
    #[cfg_attr(feature = "report-schema", schemars(with = "Artifact"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    instance: Option<Artifact>,
}

impl<'de> Deserialize<'de> for InspectFairnessToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl InspectFairnessToolArguments {
    pub fn engine_request(&self) -> FairnessRequest<'_> {
        let input = &self.0;
        FairnessRequest::InspectFairness(InspectFairnessArguments {
            source: input.source.as_str().into(),
            scenario: input.scenario.as_str().into(),
            property: input.property.as_str().into(),
            work_limit: input.work_limit.units(),
            instance: input
                .instance
                .as_ref()
                .map(|artifact| artifact.as_str().into()),
        })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct RelaxFairnessToolArguments(RelaxFairnessInput);

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RelaxFairnessInput {
    source: ModelSource,
    scenario: QueryName,
    property: QueryName,
    work_limit: WorkAllowance,
    /// Optional configuration artifact as exact JSON text, up to 1 MiB.
    #[cfg_attr(feature = "report-schema", schemars(with = "Artifact"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    instance: Option<Artifact>,
    /// Return the exact edited source and trace for one verified violation. Row zero is the baseline.
    #[cfg_attr(feature = "report-schema", schemars(with = "EvidenceOrdinal"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    evidence_row: Option<EvidenceOrdinal>,
}

impl<'de> Deserialize<'de> for RelaxFairnessToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl RelaxFairnessToolArguments {
    pub fn engine_request(&self) -> FairnessRequest<'_> {
        let input = &self.0;
        FairnessRequest::RelaxFairness(RelaxFairnessArguments {
            source: input.source.as_str().into(),
            scenario: input.scenario.as_str().into(),
            property: input.property.as_str().into(),
            work_limit: input.work_limit.units(),
            evidence_row: input.evidence_row,
            instance: input
                .instance
                .as_ref()
                .map(|artifact| artifact.as_str().into()),
        })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct CompareFairnessToolArguments(CompareFairnessInput);

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CompareFairnessInput {
    source: ModelSource,
    property: QueryName,
    work_limit: WorkAllowance,
    /// Declared scenarios in probe order. Repeats are distinct rows.
    scenarios: ScenarioNames,
    /// Optional configuration artifact as exact JSON text, up to 1 MiB.
    #[cfg_attr(feature = "report-schema", schemars(with = "Artifact"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    instance: Option<Artifact>,
    /// Optional one distinct equal-length vector per distinct scenario. Smaller or equal on every axis and smaller on at least one means lower. Minimality covers listed settings only.
    #[cfg_attr(feature = "report-schema", schemars(schema_with = "coordinate_schema"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    coordinates: Option<Vec<Vec<u8>>>,
    /// Reuse compatible complete graphs by default. Logical charges are unchanged.
    #[cfg_attr(feature = "report-schema", schemars(with = "bool"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    reuse_graph: Option<bool>,
}

impl<'de> Deserialize<'de> for CompareFairnessToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let input: CompareFairnessInput = record(d)?;
        if let Some(coordinates) = &input.coordinates {
            let scenarios: Vec<_> = input.scenarios.iter().collect();
            if !paired_coordinates(&scenarios, coordinates) {
                return Err(D::Error::custom(
                    "expected distinct, equal-length coordinates for each distinct scenario",
                ));
            }
        }
        Ok(Self(input))
    }
}

impl CompareFairnessToolArguments {
    pub fn engine_request(&self) -> FairnessRequest<'_> {
        let input = &self.0;
        FairnessRequest::CompareFairness(CompareFairnessArguments {
            source: input.source.as_str().into(),
            property: input.property.as_str().into(),
            work_limit: input.work_limit.units(),
            scenarios: input.scenarios.iter().map(str::to_owned).collect(),
            instance: input
                .instance
                .as_ref()
                .map(|artifact| artifact.as_str().into()),
            coordinates: input.coordinates.clone(),
            reuse_graph: input.reuse_graph.unwrap_or(true),
        })
    }
}

fn paired_coordinates(scenarios: &[&str], coordinates: &[Vec<u8>]) -> bool {
    let Some(first) = coordinates.first() else {
        return false;
    };
    coordinates.len() == scenarios.len()
        && first.len() <= MAX_AXES
        && coordinates.iter().all(|point| point.len() == first.len())
        && coordinates.iter().collect::<BTreeSet<_>>().len() == coordinates.len()
        && scenarios.iter().collect::<BTreeSet<_>>().len() == scenarios.len()
}

fn record<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    let Strict(raw) = Strict::deserialize(d)?;
    if !raw.is_object() {
        return Err(D::Error::custom("expected a fairness tool argument record"));
    }
    T::deserialize(&raw).map_err(D::Error::custom)
}

fn supplied<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[cfg(feature = "report-schema")]
fn coordinate_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    use schemars::JsonSchema;
    schemars::json_schema!({
        "type": "array",
        "minItems": 1,
        "maxItems": MAX_SCENARIOS,
        "uniqueItems": true,
        "items": {
            "type": "array",
            "maxItems": MAX_AXES,
            "items": u8::json_schema(generator),
        },
    })
}

//! Public tool operands for a behavior or fairness comparison.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{NameList, QueryName, Text, WorkAllowance},
};
use crate::{
    contrast::v1::Mode,
    strict_json::Strict,
    wire::{
        check::string_enum,
        contrast::{ContrastArguments, ContrastRequest},
    },
};

type ArtifactText = Text<1_048_576>;
type Observables = NameList<1, 16>;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ContrastToolArguments(Arguments);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Arguments {
    source: ModelSource,
    #[cfg_attr(feature = "report-schema", schemars(schema_with = "mode_schema"))]
    #[serde(deserialize_with = "string_enum")]
    mode: Mode,
    baseline: QueryName,
    alternative: QueryName,
    property: QueryName,
    work_limit: WorkAllowance,
    /// Optional common configuration artifact for fairness comparisons only.
    #[cfg_attr(feature = "report-schema", schemars(with = "ArtifactText"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    instance: Option<ArtifactText>,
    /// Exact Workbench trace JSON text, up to 1 MiB. Do not reserialize.
    #[cfg_attr(feature = "report-schema", schemars(with = "ArtifactText"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    baseline_trace: Option<ArtifactText>,
    /// Behavior only. Choose declared state variables from describe to compare over the aligned prefix.
    #[cfg_attr(feature = "report-schema", schemars(with = "Observables"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    observables: Option<Observables>,
    /// Optional state in the baseline trace. Zero is the initial state.
    #[cfg_attr(feature = "report-schema", schemars(with = "u32"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    state: Option<u32>,
}

impl<'de> Deserialize<'de> for ContrastToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(raw) = Strict::deserialize(d)?;
        if !raw.is_object() {
            return Err(D::Error::custom("expected a contrast tool argument record"));
        }
        let input = Arguments::deserialize(&raw).map_err(D::Error::custom)?;
        if input.observables.is_some() && input.mode != Mode::Behavior {
            return Err(D::Error::custom("observables require behavior contrast"));
        }
        Ok(Self(input))
    }
}

impl ContrastToolArguments {
    pub fn engine_request(&self) -> ContrastRequest<'_> {
        let input = &self.0;
        ContrastRequest::Contrast(ContrastArguments {
            source: input.source.as_str().into(),
            mode: input.mode,
            baseline: input.baseline.as_str().into(),
            alternative: input.alternative.as_str().into(),
            property: input.property.as_str().into(),
            instance: input.instance.as_ref().map(|value| value.as_str().into()),
            baseline_trace: input
                .baseline_trace
                .as_ref()
                .map(|value| value.as_str().into()),
            observables: input
                .observables
                .iter()
                .flat_map(NameList::iter)
                .map(str::to_owned)
                .collect(),
            state: input.state,
            work_limit: Some(input.work_limit.units()),
        })
    }
}

fn supplied<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[cfg(feature = "report-schema")]
fn mode_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    <Mode as schemars::JsonSchema>::json_schema(generator)
}

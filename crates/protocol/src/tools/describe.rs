//! Public arguments for model_workbench_describe.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::ModelSource;
use crate::{
    strict_json::Strict,
    wire::describe::{DescribeArguments, DescribeRequest},
};

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct DescribeToolArguments(Arguments);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Arguments {
    source: ModelSource,
    /// List enums with at least two payload-free variants, in declaration order within each enum. Use inspect_reduction to check a proposed group.
    #[serde(
        default,
        deserialize_with = "supplied_flag",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "report-schema", schemars(with = "bool"))]
    include_reduction_choices: Option<bool>,
    /// Suggest fairness comparison candidates by matching fixed scope and binding expressions. Compare IDs only for the same property in one reply.
    #[serde(
        default,
        deserialize_with = "supplied_flag",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "report-schema", schemars(with = "bool"))]
    include_fairness_groups: Option<bool>,
    /// Include editor-locations/v2 with half-open UTF-8 declaration, guard and assignment spans. Omit for compact output.
    #[serde(
        default,
        deserialize_with = "supplied_flag",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "report-schema", schemars(with = "bool"))]
    include_action_locations: Option<bool>,
}

impl<'de> Deserialize<'de> for DescribeToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(raw) = Strict::deserialize(d)?;
        if !raw.is_object() {
            return Err(D::Error::custom("expected a Describe tool argument record"));
        }
        Arguments::deserialize(&raw)
            .map(Self)
            .map_err(D::Error::custom)
    }
}

impl DescribeToolArguments {
    pub fn engine_request(&self) -> DescribeRequest<'_> {
        DescribeRequest::Describe(DescribeArguments {
            source: self.0.source.as_str().into(),
            include_variables: true,
            include_reduction_choices: self.0.include_reduction_choices.unwrap_or_default(),
            include_fairness_groups: self.0.include_fairness_groups.unwrap_or_default(),
            include_action_locations: self.0.include_action_locations.unwrap_or_default(),
            ..Default::default()
        })
    }
}

fn supplied_flag<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    bool::deserialize(d).map(Some)
}

//! Public arguments for model_workbench_check_verified.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{Text, WorkAllowance},
};
use crate::{
    check::v2::SolverMode,
    strict_json::Strict,
    wire::check::{CheckOptions, CheckRequest, VerifiedCheckArguments, string_enum},
};

const QUERY_NAME_LIMIT: usize = 65_536;
const INSTANCE_LIMIT: usize = 1_048_576;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct VerifiedCheckToolArguments(Arguments);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Arguments {
    source: ModelSource,
    scenario: Text<QUERY_NAME_LIMIT>,
    property: Text<QUERY_NAME_LIMIT>,
    #[cfg_attr(feature = "report-schema", schemars(schema_with = "solver_schema"))]
    #[serde(deserialize_with = "string_enum")]
    solver: SolverMode,
    work_limit: WorkAllowance,
    /// Optional configuration artifact as exact JSON text, up to 1 MiB.
    #[cfg_attr(feature = "report-schema", schemars(with = "Text<INSTANCE_LIMIT>"))]
    #[serde(
        default,
        deserialize_with = "supplied_instance",
        skip_serializing_if = "Option::is_none"
    )]
    instance: Option<Text<INSTANCE_LIMIT>>,
}

impl<'de> Deserialize<'de> for VerifiedCheckToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(raw) = Strict::deserialize(d)?;
        if !raw.is_object() {
            return Err(D::Error::custom(
                "expected a verified check tool argument record",
            ));
        }
        Arguments::deserialize(&raw)
            .map(Self)
            .map_err(D::Error::custom)
    }
}

impl VerifiedCheckToolArguments {
    pub fn engine_request(&self) -> CheckRequest<'_> {
        CheckRequest::CheckVerified(VerifiedCheckArguments {
            source: self.0.source.as_str().into(),
            scenario: self.0.scenario.as_str().into(),
            property: self.0.property.as_str().into(),
            solver: self.0.solver,
            instance: self
                .0
                .instance
                .as_ref()
                .map(|artifact| artifact.as_str().into()),
            options: CheckOptions {
                work_limit: Some(self.0.work_limit.units()),
                ..CheckOptions::default()
            },
        })
    }
}

fn supplied_instance<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Text<INSTANCE_LIMIT>>, D::Error> {
    Text::deserialize(d).map(Some)
}

#[cfg(feature = "report-schema")]
fn solver_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    <SolverMode as schemars::JsonSchema>::json_schema(generator)
}

//! Public arguments for model_workbench_check.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{QueryName, WorkAllowance},
};
use crate::{
    check::v2::{CanonicalRows, ExecutionMode, GenerationMode},
    strict_json::Strict,
    wire::check::{CheckOptions, CheckRequest, OrdinaryCheckArguments, string_enum},
};

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct OrdinaryCheckToolArguments(Arguments);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Arguments {
    source: ModelSource,
    scenario: QueryName,
    property: QueryName,
    work_limit: WorkAllowance,
    /// Configuration generation. Defaults to auto. Projected represents unread structural constants.
    #[cfg_attr(
        feature = "report-schema",
        schemars(schema_with = "inline_schema::<GenerationMode>")
    )]
    #[serde(
        default,
        deserialize_with = "optional_string_enum",
        skip_serializing_if = "Option::is_none"
    )]
    generation: Option<GenerationMode>,
    /// Defaults to auto. Enumerate disables direct initialization and shortcuts for relational actions.
    #[cfg_attr(
        feature = "report-schema",
        schemars(schema_with = "inline_schema::<ExecutionMode>")
    )]
    #[serde(
        default,
        deserialize_with = "optional_string_enum",
        skip_serializing_if = "Option::is_none"
    )]
    execution: Option<ExecutionMode>,
    /// Ordered names of 1–32 distinct maps that uniquely identify anonymous rows. Do not combine with projected generation.
    #[cfg_attr(feature = "report-schema", schemars(with = "CanonicalToolKeys"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    canonical_keys: Option<CanonicalToolKeys>,
    /// Return the exact trace for a witnessed execution, otherwise null. Replay separately. Omit for a compact summary.
    #[cfg_attr(feature = "report-schema", schemars(with = "bool"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    include_trace: Option<bool>,
    /// Return instance_artifact as exact JSON text when this check selected a configuration, otherwise null. Pass unchanged as instance to check_verified.
    #[cfg_attr(feature = "report-schema", schemars(with = "bool"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    include_instance: Option<bool>,
}

impl<'de> Deserialize<'de> for OrdinaryCheckToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(raw) = Strict::deserialize(d)?;
        if !raw.is_object() {
            return Err(D::Error::custom(
                "expected an ordinary check tool argument record",
            ));
        }
        Arguments::deserialize(&raw)
            .map(Self)
            .map_err(D::Error::custom)
    }
}

impl OrdinaryCheckToolArguments {
    pub fn engine_request(&self) -> CheckRequest<'_> {
        CheckRequest::Check(OrdinaryCheckArguments {
            source: self.0.source.as_str().into(),
            scenario: self.0.scenario.as_str().into(),
            property: self.0.property.as_str().into(),
            include_trace: self.0.include_trace.unwrap_or_default(),
            include_instance: self.0.include_instance.unwrap_or_default(),
            options: CheckOptions {
                work_limit: Some(self.0.work_limit.units()),
                generation: self.0.generation.unwrap_or_default(),
                execution: self.0.execution.unwrap_or_default(),
                symmetry: self.0.canonical_keys.as_ref().map(|keys| CanonicalRows {
                    keys: keys.0.iter().map(|name| name.as_str().to_owned()).collect(),
                }),
            },
        })
    }
}

fn supplied<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn optional_string_enum<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    string_enum(d).map(Some)
}

#[cfg(feature = "report-schema")]
fn inline_schema<T: schemars::JsonSchema>(
    generator: &mut schemars::SchemaGenerator,
) -> schemars::Schema {
    T::json_schema(generator)
}

const MAX_CANONICAL_KEYS: usize = 32;

#[derive(Debug, Deserialize, Serialize)]
#[serde(try_from = "Vec<QueryName>")]
struct CanonicalToolKeys(Vec<QueryName>);

impl TryFrom<Vec<QueryName>> for CanonicalToolKeys {
    type Error = &'static str;

    fn try_from(keys: Vec<QueryName>) -> Result<Self, Self::Error> {
        if !(1..=MAX_CANONICAL_KEYS).contains(&keys.len()) {
            return Err("expected 1–32 canonical keys");
        }
        if keys
            .iter()
            .map(QueryName::as_str)
            .collect::<BTreeSet<_>>()
            .len()
            != keys.len()
        {
            return Err("canonical keys must be distinct");
        }
        Ok(Self(keys))
    }
}

#[cfg(feature = "report-schema")]
impl schemars::JsonSchema for CanonicalToolKeys {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "CanonicalToolKeys".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "array",
            "items": <QueryName as schemars::JsonSchema>::json_schema(generator),
            "minItems": 1,
            "maxItems": MAX_CANONICAL_KEYS,
            "uniqueItems": true,
        })
    }
}

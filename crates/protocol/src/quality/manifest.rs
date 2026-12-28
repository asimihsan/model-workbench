//! Quality probe requests for the supported manifest versions.

use std::{collections::BTreeSet, fmt, num::NonZeroU64, path::PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::{
    GroundedAction, Value,
    strict_json::{Strict, binding_shapes, value_shapes},
};

pub(super) const MAX_PROBES: usize = 128;
pub const MANIFEST_BYTE_LIMIT: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum ManifestSchema {
    #[serde(rename = "model-workbench/quality-probes/v1")]
    V1,
    #[serde(rename = "model-workbench/quality-probes/v2")]
    V2,
    #[serde(rename = "model-workbench/quality-probes/v3")]
    V3,
}

impl ManifestSchema {
    pub fn number(self) -> u8 {
        match self {
            Self::V1 => 1,
            Self::V2 => 2,
            Self::V3 => 3,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: ManifestSchema,
    pub probes: Vec<Probe>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub id: String,
    pub scenario: String,
    pub property: String,
    pub instance: Option<PathBuf>,
    pub probe: Operation,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "report-schema", schemars(with = "Expectation"))]
    pub expect: Option<Expectation>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Actions {},
    Trigger {},
    Fault {},
    Branch {
        source_sha256: String,
        start: usize,
        end: usize,
    },
    Witness {
        trace: PathBuf,
        required: Vec<GroundedAction>,
    },
}

impl Operation {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Actions {} => "actions",
            Self::Trigger {} => "trigger",
            Self::Fault {} => "fault",
            Self::Branch { .. } => "branch",
            Self::Witness { .. } => "witness",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Expectation {
    #[serde(rename = "holds_with_all_pending")]
    AllPending {
        #[serde(deserialize_with = "count", serialize_with = "write_count")]
        #[cfg_attr(feature = "report-schema", schemars(with = "String"))]
        bindings: NonZeroU64,
    },
    #[serde(rename = "holds_with_entity_pending")]
    EntityPending {
        projection: EntityCoverageProjection,
    },
    #[serde(rename = "holds_with_visited_arms")]
    VisitedArms {
        #[serde(deserialize_with = "arm_indices")]
        arms: Vec<u8>,
    },
}

/// The intended entity interpretation of a quantified progress obligation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EntityCoverageProjection {
    pub sort: String,
    pub entities: Vec<String>,
    pub map: String,
    pub pending: Value,
    pub completed: Value,
}

impl Expectation {
    pub fn is_branch(&self) -> bool {
        matches!(self, Self::VisitedArms { .. })
    }

    pub fn projection(&self) -> Option<&EntityCoverageProjection> {
        match self {
            Self::EntityPending { projection } => Some(projection),
            _ => None,
        }
    }
}

impl Manifest {
    /// Decode JSON and check version, inventory, and operation/expectation pairing.
    /// The engine resolves model names, scope, source spans, and supplied values.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > MANIFEST_BYTE_LIMIT {
            return Err(de::Error::custom("quality manifest exceeds its byte limit"));
        }
        let Strict(raw) = serde_json::from_slice(bytes)?;
        if !raw.is_object()
            || !raw["probes"]
                .as_array()
                .is_some_and(|probes| probes.iter().all(probe_shape))
        {
            return Err(de::Error::custom(
                "expected a quality manifest object with probe objects",
            ));
        }
        let manifest: Self = serde_json::from_value(raw)?;
        manifest
            .validate()
            .map_err(<serde_json::Error as de::Error>::custom)?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        if self.probes.is_empty()
            || self.probes.len() > MAX_PROBES
            || self
                .probes
                .iter()
                .any(|probe| probe.id.is_empty() || !ids.insert(probe.id.as_str()))
        {
            return Err(format!(
                "quality manifest needs 1 to {MAX_PROBES} probes with unique, nonempty ids"
            ));
        }
        let has_expectation = self.probes.iter().any(|probe| probe.expect.is_some());
        if self.schema == ManifestSchema::V1 && has_expectation {
            return Err("quality probes v1 does not accept expectations".into());
        }
        if self.schema != ManifestSchema::V1 && !has_expectation {
            return Err(format!(
                "quality probes v{} requires at least one expectation",
                self.schema.number()
            ));
        }

        for probe in &self.probes {
            let expects_branch = probe.expect.as_ref().is_some_and(Expectation::is_branch);
            if self.schema != ManifestSchema::V3
                && (expects_branch || matches!(probe.probe, Operation::Branch { .. }))
            {
                return Err("branch coverage requires quality probes v3".into());
            }
            if let Some(expectation) = &probe.expect {
                match (&probe.probe, expectation) {
                    (Operation::Branch { .. }, Expectation::VisitedArms { arms }) => {
                        let distinct: BTreeSet<_> = arms.iter().copied().collect();
                        if arms.is_empty()
                            || distinct.len() != arms.len()
                            || arms.iter().any(|arm| *arm >= 64)
                        {
                            return Err(
                                "arms must contain unique zero-based indices from 0 to 63".into()
                            );
                        }
                    }
                    (
                        Operation::Trigger {},
                        Expectation::AllPending { .. } | Expectation::EntityPending { .. },
                    ) => {}
                    (_, Expectation::VisitedArms { .. }) => {
                        return Err("only branch probes accept arm coverage expectations".into());
                    }
                    _ => {
                        return Err(
                            "only trigger probes accept pending coverage expectations".into()
                        );
                    }
                }
            }
        }
        Ok(())
    }
}

fn probe_shape(probe: &serde_json::Value) -> bool {
    let operation = &probe["probe"];
    let expectation = &probe["expect"];
    probe.is_object()
        && operation.is_object()
        && (operation["kind"] != "witness"
            || operation["required"].as_array().is_some_and(|calls| {
                calls
                    .iter()
                    .all(|call| call.is_object() && binding_shapes(&call["arguments"]))
            }))
        && (expectation["kind"] != "holds_with_entity_pending"
            || (expectation["projection"].is_object()
                && value_shapes(&expectation["projection"]["pending"])
                && value_shapes(&expectation["projection"]["completed"])))
}

// Omission is allowed. An explicit null would conceal a missing assertion.
fn present<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Expectation>, D::Error> {
    struct ExpectationObject;

    impl<'de> de::Visitor<'de> for ExpectationObject {
        type Value = Option<Expectation>;

        fn expecting(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
            output.write_str("a quality expectation object")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, fields: M) -> Result<Self::Value, M::Error> {
            Expectation::deserialize(de::value::MapAccessDeserializer::new(fields)).map(Some)
        }
    }

    input.deserialize_map(ExpectationObject)
}

fn count<'de, D: Deserializer<'de>>(input: D) -> Result<NonZeroU64, D::Error> {
    let text = String::deserialize(input)?;
    if text.bytes().all(|byte| byte.is_ascii_digit())
        && let Ok(bindings) = text.parse()
    {
        return Ok(bindings);
    }
    Err(de::Error::custom(
        "bindings must be a positive decimal string within the u64 limit",
    ))
}

fn write_count<S: Serializer>(count: &NonZeroU64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(count)
}

fn arm_indices<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<u8>, D::Error> {
    let arms = Vec::<u8>::deserialize(input)?;
    let distinct = arms.iter().copied().collect::<BTreeSet<_>>();
    if arms.is_empty() || distinct.len() != arms.len() || arms.iter().any(|arm| *arm >= 64) {
        return Err(de::Error::custom(
            "arms must contain unique zero-based indices from 0 to 63",
        ));
    }
    Ok(arms)
}

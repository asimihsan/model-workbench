//! Versioned evidence for a page of ordinary labeled enumeration.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize, de};

use crate::{
    WorkUnits,
    configuration::Configuration,
    strict_json::{Strict, binding_shapes},
};

pub const INSTANCE_PAGE_LIMIT: usize = 128;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/enumeration/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Labeled,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Exhausted,
    More,
    Cutoff,
    NoInstance,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Report {
    pub schema: Schema,
    pub coverage: Coverage,
    pub scenario: String,
    pub property: String,
    pub status: Status,
    pub work: WorkUnits,
    pub candidates_started: WorkUnits,
    pub admissible_instances: WorkUnits,
    pub configurations: Vec<Configuration>,
}

impl Report {
    /// Decode a page and check completeness claims, counts and common provenance.
    /// Checking admission and cursor validity still requires the original model.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        let configurations = value["configurations"].as_array().ok_or_else(invalid)?;
        if configurations.len() > INSTANCE_PAGE_LIMIT
            || configurations.iter().any(|entry| {
                let artifact = &entry["artifact"];
                let payload = &artifact["payload"];
                let instance = &payload["instance"];
                !entry.is_object()
                    || !artifact.is_object()
                    || !payload.is_object()
                    || !instance.is_object()
                    || !instance["scope"].is_object()
                    || !binding_shapes(&instance["bindings"])
            })
        {
            return Err(invalid());
        }
        let report: Self = serde_json::from_value(value)?;
        let rows = report.configurations.len() as u64;
        let admissible = report.admissible_instances.0;
        let coherent_status = match report.status {
            Status::Exhausted => admissible > 0,
            Status::More => rows > 0 && admissible > rows,
            Status::Cutoff => true,
            Status::NoInstance => rows == 0 && admissible == 0,
        };
        let candidates = report.candidates_started.0;
        if !coherent_status
            || rows > admissible
            || admissible > candidates
            || candidates > report.work.0
            || (report.status != Status::Cutoff && report.work.0 == 0)
        {
            return Err(invalid());
        }
        if let Some(first) = report.configurations.first() {
            let origin = &first.artifact.payload;
            if !digest(&origin.source_sha256) {
                return Err(invalid());
            }
            let mut digests = BTreeSet::new();
            let mut assignments = BTreeSet::new();
            for (index, row) in report.configurations.iter().enumerate() {
                let payload = &row.artifact.payload;
                let bindings: BTreeMap<_, _> = payload
                    .instance
                    .bindings
                    .iter()
                    .map(|binding| (binding.name.as_str(), &binding.value))
                    .collect();
                if row.artifact.version != 1
                    || payload.model != origin.model
                    || payload.source_sha256 != origin.source_sha256
                    || payload.origin_scenario != report.scenario
                    || payload.instance.scope != origin.instance.scope
                    || !digest(&row.artifact.sha256)
                    || !digests.insert(row.artifact.sha256.as_str())
                    || bindings.len() != payload.instance.bindings.len()
                    || !assignments.insert(bindings)
                    || row.file.is_some() != first.file.is_some()
                    || row
                        .file
                        .as_ref()
                        .is_some_and(|file| *file != format!("instance-{:03}.json", index + 1))
                {
                    return Err(invalid());
                }
            }
        }
        Ok(report)
    }
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn invalid() -> serde_json::Error {
    de::Error::custom("inconsistent exhaustive enumeration report")
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Report>()
}

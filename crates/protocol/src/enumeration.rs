//! Versioned evidence for a page of ordinary labeled enumeration.

use serde::{Deserialize, Serialize, de};

use crate::{
    WorkUnits,
    configuration::{Configuration, configuration_page_shapes, valid_configuration_page},
    strict_json::Strict,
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
        if !configuration_page_shapes(&value["configurations"], INSTANCE_PAGE_LIMIT) {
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
        if !valid_configuration_page(&report.configurations, &report.scenario) {
            return Err(invalid());
        }
        Ok(report)
    }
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

//! Version 2 result payload shared by single checks and batch rows.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

mod batch;
pub(crate) mod batch_stream;
mod decode;
mod envelope;
mod envelope_decode;
pub(crate) use decode::{unique_bindings, valid_digest};
pub(crate) use envelope_decode::{query_matches, validate_diagnostic};
mod policy;
mod selection;
mod structural_sat;
mod study_batch;
pub use crate::quality::v3::DiagnosticKind;
pub use batch::*;
pub use envelope::*;
pub use policy::*;
pub use selection::*;
pub use structural_sat::*;
pub use study_batch::*;

use crate::{Instance, Lasso, SelectionInfo, Witness, WorkUnits};

/// Portable result of a completed or interrupted check. This type serializes a
/// report and does not verify evidence received from another process.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct CheckResultV2<'a> {
    pub source_sha256: Cow<'a, str>,
    pub selection: Cow<'a, SelectionInfo>,
    pub solver: SolverSelection,
    pub verdict: Verdict,
    pub expectation: Option<Expectation>,
    pub judgement: Option<Judgement>,
    pub instance: Option<Cow<'a, Instance>>,
    pub work_limit: WorkUnits,
    pub evidence: Evidence<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    NoAdmissibleConfiguration,
    Cutoff,
    Unsupported,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence<'a> {
    Exhaustive {
        generation: GenerationEngine,
        coverage: Coverage,
        execution: ExecutionInfo,
        stats: CheckStatistics,
        witness: Option<Cow<'a, Witness>>,
        lasso: Option<Cow<'a, Lasso>>,
    },
    ExhaustiveNoInstance,
    StructuralSat(StructuralSat),
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct CheckStatistics {
    pub work: WorkUnits,
    pub structural_work: WorkUnits,
    pub transition_work: WorkUnits,
    pub candidates_started: WorkUnits,
    pub admissible_instances: WorkUnits,
    pub states: WorkUnits,
    pub named_edges: WorkUnits,
}

/// Generate the version 2 single-check serialization schema.
#[cfg(feature = "report-schema")]
pub fn single_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Report<'static>>()
}

/// Generate the version 2 batch serialization schema.
#[cfg(feature = "report-schema")]
pub fn batch_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Envelope<'static>>()
}

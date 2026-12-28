//! Engine-independent quality reports emitted by the native CLI.

use serde::{Deserialize, Serialize};

mod validation;

use super::manifest::{Expectation, ManifestSchema, Operation};
use super::v3::ActionActivity;
use crate::{Atom, Binding, GroundedAction, Instance, Scope, Value, WorkUnits};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum ReportSchema {
    #[serde(rename = "model-workbench/quality/v1")]
    V1,
    #[serde(rename = "model-workbench/quality/v2")]
    V2,
    #[serde(rename = "model-workbench/quality/v3")]
    V3,
}

impl From<ManifestSchema> for ReportSchema {
    fn from(schema: ManifestSchema) -> Self {
        match schema {
            ManifestSchema::V1 => Self::V1,
            ManifestSchema::V2 => Self::V2,
            ManifestSchema::V3 => Self::V3,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct QualityReport {
    pub schema: ReportSchema,
    pub engine: ReportEngine,
    pub source_sha256: String,
    pub probes: Vec<ProbeReport>,
    #[serde(flatten)]
    pub completion: ReportCompletion,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReportEngine {
    pub version: String,
    pub revision: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ReportCompletion {
    pub status: ReportStatus,
    pub work: WorkUnits,
    pub work_limit: WorkUnits,
    pub work_is_lower_bound: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    Complete,
    Cutoff,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProbeStatus {
    Complete,
    Cutoff,
    Error,
    Unstarted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProbeKind {
    Actions,
    Trigger,
    Fault,
    Branch,
    Witness,
}

impl From<&Operation> for ProbeKind {
    fn from(operation: &Operation) -> Self {
        match operation {
            Operation::Actions {} => Self::Actions,
            Operation::Trigger {} => Self::Trigger,
            Operation::Fault {} => Self::Fault,
            Operation::Branch { .. } => Self::Branch,
            Operation::Witness { .. } => Self::Witness,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ProbeReport {
    pub id: String,
    pub kind: ProbeKind,
    pub scenario: String,
    pub property: String,
    pub status: ProbeStatus,
    pub evidence: Option<Evidence>,
    pub diagnostic: Option<ReportDiagnostic>,
    #[serde(flatten)]
    pub assertion: Option<Assertion>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Assertion {
    pub expect: Option<Expectation>,
    pub judgement: Option<Judgement>,
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Judgement {
    Met,
    Unmet,
    Unresolved,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReportDiagnostic {
    pub kind: DiagnosticKind,
    pub message: String,
    pub span: Option<SourceRange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticKind {
    Input,
    Unsupported,
    Evaluation,
    Cutoff,
    NoInstance,
    NoInitialState,
    InvalidReplay,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SourceRange {
    pub start: WorkUnits,
    pub end: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum Evidence {
    Branch(BranchEvidence),
    Standard(Box<StandardEvidence>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub model: String,
    pub scenario: String,
    pub property: String,
    pub scope: Scope,
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    Cutoff,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Holds => "holds",
            Self::Found => "found",
            Self::Violation => "violation",
            Self::Unreachable => "unreachable",
            Self::InstanceFound => "instance-found",
            Self::InstanceNotFound => "instance-not-found",
            Self::Cutoff => "cutoff",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BranchEvidence {
    pub work: WorkUnits,
    pub work_is_lower_bound: bool,
    pub selection: Option<Selection>,
    pub result: Option<BranchResult>,
    pub branches: Option<Branches>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BranchResult {
    pub verdict: Verdict,
    pub states: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Branches {
    pub start: usize,
    pub end: usize,
    pub arm_count: u8,
    pub entered_arms: Vec<u8>,
    pub exhaustive: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StandardEvidence {
    pub finding: QualityFinding,
    pub work: WorkUnits,
    pub work_is_lower_bound: bool,
    pub selection: Selection,
    pub requested_instance: Option<Instance>,
    pub result: Option<CheckResult>,
    pub trigger_coverage: Option<TriggerCoverage>,
    pub verified_witness: Option<QualityWitness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_activity: Option<ActionActivity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_projection: Option<EntityProjectionReport>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CheckResult {
    pub verdict: Verdict,
    pub states: WorkUnits,
    pub named_edges: WorkUnits,
    pub has_witness: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum TriggerCoverage {
    NotApplicable {},
    NotStarted {},
    Observed {
        exhaustive: bool,
        admissible_instances: WorkUnits,
        initialized_instances: WorkUnits,
        responses: Vec<ResponseCoverage>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ResponseCoverage {
    pub no_trigger: WorkUnits,
    pub immediate: WorkUnits,
    pub pending: WorkUnits,
    pub pending_seeds: WorkUnits,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum QualityFinding {
    #[default]
    Unknown,
    TriggerPresent,
    TriggerAbsent,
    FaultReachable,
    FaultUnreachable,
    WitnessRequirementsMet,
    WitnessEventsMissing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct QualityEvent {
    pub required: GroundedAction,
    pub first_call: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct QualityWitness {
    pub trace_sha256: String,
    pub instance: Instance,
    pub calls: usize,
    pub complete: bool,
    pub events: Vec<QualityEvent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum EntityProjectionFinding {
    Matches,
    Mismatch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EntityProjectionKey {
    BoundEntity,
    Literal { entity: Atom },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EntityProjectionComparison {
    pub map: String,
    pub key: EntityProjectionKey,
    pub value: Value,
    pub missing_entities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EntityProjectionReport {
    pub finding: EntityProjectionFinding,
    pub trigger: EntityProjectionComparison,
    pub response: EntityProjectionComparison,
}

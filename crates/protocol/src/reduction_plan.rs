//! Versioned admission reports for explicit behavioral reduction.

use std::{borrow::Cow, collections::BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    WorkUnits,
    check::v2::{DiagnosticReport, Engine, validate_diagnostic},
    configuration::valid_digest,
    reduced_safety::{AtomClass, valid_classes},
};

/// Maximum encoded size of a portable reduction plan.
pub const REPORT_BYTE_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/reduction-plan/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report<'a> {
    pub schema: Schema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub request: Request<'a>,
    pub decision: Decision<'a>,
    pub work: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Request<'a> {
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub work_limit: WorkUnits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis_work_limit: Option<WorkUnits>,
    pub classes: Vec<AtomClass<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Decision<'a> {
    Ready {
        required_state: Vec<String>,
        omitted_state: Vec<String>,
    },
    Declined {
        reason: Decline,
        detail: Option<Cow<'a, str>>,
    },
    Cutoff {
        phase: Phase,
    },
    NoAdmissibleConfiguration,
    Error {
        diagnostic: DiagnosticReport<'a>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Planning,
    DependencyAnalysis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Decline {
    ObservationMode,
    QueryKind,
    FixedConfiguration,
    TransitionForm,
    DependencyFootprint,
    ArgumentLayout,
    SymmetryClass,
    SymmetryLayout,
    SymmetryLift,
    SymmetryCertificate,
}

impl Decline {
    pub fn description(self) -> &'static str {
        match self {
            Self::ObservationMode => "the requested observations require labeled search",
            Self::QueryKind => "select a declared state invariant",
            Self::FixedConfiguration => "bind every constant in the selected scenario",
            Self::TransitionForm => "this transition form is outside certified guarded updates",
            Self::DependencyFootprint => "could not certify a sound state dependency closure",
            Self::ArgumentLayout => "action arguments exceed the supported retention bounds",
            Self::SymmetryClass => "select supported classes of distinct enum variants",
            Self::SymmetryLayout => "the model's state layout is outside ordered symmetry",
            Self::SymmetryLift => "the requested swap cannot be restricted to the retained state",
            Self::SymmetryCertificate => {
                "could not certify that the swap preserves the model and invariant"
            }
        }
    }
}

impl Report<'static> {
    /// Decode a bounded planning claim and validate its report contract.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > REPORT_BYTE_LIMIT {
            return Err(serde::de::Error::custom(
                "reduction plan exceeds its byte limit",
            ));
        }
        let crate::strict_json::Strict(value) = serde_json::from_slice(bytes)?;
        let report = Self::deserialize(&value)?;
        let source = report.source_sha256.as_deref();
        if serde_json::to_value(&report)? != value
            || report.work.0 > report.request.work_limit.0
            || source.is_some_and(|digest| !valid_digest(digest))
            || (source.is_none() && !matches!(report.decision, Decision::Error { .. }))
        {
            return Err(serde::de::Error::custom("inconsistent reduction plan"));
        }
        if let Some(cap) = report.request.analysis_work_limit
            && matches!(
                report.decision,
                Decision::Cutoff {
                    phase: Phase::DependencyAnalysis
                }
            )
            && (report.work.0 <= cap.0 || report.work.0 >= report.request.work_limit.0)
        {
            return Err(serde::de::Error::custom(
                "inconsistent dependency analysis cutoff",
            ));
        }
        if let Decision::Error { diagnostic } = &report.decision {
            validate_diagnostic(diagnostic)?;
        }
        if matches!(
            report.decision,
            Decision::Ready { .. }
                | Decision::NoAdmissibleConfiguration
                | Decision::Cutoff {
                    phase: Phase::DependencyAnalysis
                }
        ) && !valid_classes(&report.request.classes)
        {
            return Err(serde::de::Error::custom(
                "invalid reduction plan symmetry classes",
            ));
        }
        if let Decision::Ready {
            required_state,
            omitted_state,
        } = &report.decision
        {
            if report.work.0 == 0 || report.request.analysis_work_limit == Some(WorkUnits(0)) {
                return Err(serde::de::Error::custom("invalid ready plan work"));
            }
            let mut names = BTreeSet::new();
            if required_state
                .iter()
                .chain(omitted_state)
                .any(|name| name.is_empty() || !names.insert(name))
            {
                return Err(serde::de::Error::custom("repeated or empty state variable"));
            }
        }
        Ok(report)
    }
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Report<'static>>()
}

use serde::{Deserialize, Serialize};

use super::{
    RefinementMapping, RefinementReport, RefinementSelection, RefinementSide, charge, input,
    prepare, refinement_error, resolve,
};
use crate::{
    Diagnostic, DiagnosticKind, Document, Witness,
    bindings::decode,
    trace::{decode_edge, replay_input},
};
use model_workbench_core as core;

const SCHEMA: &str = "model-workbench/refinement-prefix/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefinementObligation {
    Initial,
    Transition,
    Safety,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefinementEvidence {
    pub schema: String,
    pub concrete: RefinementEvidenceSide,
    pub abstraction: RefinementEvidenceSide,
    pub mapping: RefinementMapping,
    pub obligation: RefinementObligation,
    pub prefix: Witness,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefinementEvidenceSide {
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
}

impl RefinementEvidence {
    /// Serialize the evidence within the replay byte limit.
    pub fn encode(&self) -> Result<Vec<u8>, Diagnostic> {
        crate::trace::encode_bounded_json(self)
    }
}

impl From<&RefinementSide> for RefinementEvidenceSide {
    fn from(side: &RefinementSide) -> Self {
        Self {
            source_sha256: side.source_sha256.clone(),
            scenario: side.selection.scenario.clone(),
            property: side.selection.property.clone(),
        }
    }
}

impl RefinementReport<'_> {
    /// Bind a failing prefix to the exact two model sources and named mapping.
    pub fn evidence(&self, obligation: RefinementObligation) -> Option<RefinementEvidence> {
        let failure = match obligation {
            RefinementObligation::Initial => &self.initial,
            RefinementObligation::Transition => &self.transitions,
            RefinementObligation::Safety => &self.safety,
        };
        Some(RefinementEvidence {
            schema: SCHEMA.to_owned(),
            concrete: (&self.concrete).into(),
            abstraction: (&self.abstraction).into(),
            mapping: self.mapping.as_ref().clone(),
            obligation,
            prefix: failure.first.clone()?,
        })
    }
}

/// Check the concrete trace and the claimed failure against both original
/// sources. The result gives charged work without repeating graph exploration.
pub fn replay_refinement(
    concrete: &Document,
    abstraction: &Document,
    evidence: &RefinementEvidence,
    work_limit: u64,
) -> Result<u64, Diagnostic> {
    if evidence.schema != SCHEMA {
        return Err(input("unsupported refinement evidence schema"));
    }
    let bind = |document: &Document, side: &RefinementEvidenceSide| {
        if document.source_sha256() != side.source_sha256 {
            return Err(Diagnostic::new(
                DiagnosticKind::InvalidReplay,
                "refinement source digest does not match",
            ));
        }
        prepare(RefinementSelection {
            document,
            scenario: &side.scenario,
            property: &side.property,
        })
    };
    let concrete = bind(concrete, &evidence.concrete)?;
    let abstraction = bind(abstraction, &evidence.abstraction)?;
    let meter = core::Meter::new(Some(work_limit));
    let resolved = resolve(&concrete, &abstraction, &evidence.mapping, &meter)?;
    let initial = decode(
        &concrete.selected.atoms,
        &concrete.selected.variables,
        &evidence.prefix.initial,
        &meter,
    )
    .map_err(replay_input)?;
    let edges = evidence
        .prefix
        .steps
        .iter()
        .map(|edge| {
            charge(&meter)?;
            decode_edge(&concrete.selected, edge, &meter).map_err(replay_input)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let obligation = match evidence.obligation {
        RefinementObligation::Initial => core::RefinementObligation::Initial,
        RefinementObligation::Transition => core::RefinementObligation::Transition,
        RefinementObligation::Safety => core::RefinementObligation::Safety,
    };
    core::replay_refinement_prefix(
        concrete.input(),
        abstraction.input(),
        &resolved,
        obligation,
        &core::Witness { initial, edges },
        &meter,
    )
    .map_err(|error| refinement_error(error, meter.work()))?;
    Ok(meter.work())
}
